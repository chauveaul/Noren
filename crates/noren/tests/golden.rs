//! Golden images (NORE-472): each `tests/golden/<case>/` config and style sheet is run as a
//! real bar, drawn offscreen (`noren msg screenshot`, no Screen Recording needed) and compared
//! with `expected@<scale>x.png` there.
//!
//! Needs a GUI session, so it's ignored by default:
//!   cargo test -p noren --test golden -- --ignored
//! On a mismatch, `target/golden/<case>/` gets `actual.png` and `diff.png` (differing pixels
//! red over a faded expected image); CI uploads that folder. `NOREN_GOLDEN_UPDATE=1` (re)records
//! the goldens, and a missing golden is recorded and reported as a failure.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A channel differing by more than this marks the pixel as different (text antialiasing
/// shifts a little between macOS versions).
const CHANNEL_TOLERANCE: u8 = 48;
/// The share of differing pixels a golden tolerates.
const MAX_DIFFERING: f64 = 0.005;

struct Image {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

fn read_png(path: &Path) -> Option<Image> {
    let mut dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf
            .chunks(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some(Image {
        w: info.width,
        h: info.height,
        rgba,
    })
}

fn write_png(path: &Path, img: &Image) {
    let f = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.w, img.h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().expect("png header");
    w.write_image_data(&img.rgba).expect("png data");
}

/// The share of differing pixels, and a diff image: differing pixels red, the rest the
/// expected image faded.
fn compare(expected: &Image, actual: &Image) -> (f64, Image) {
    let mut diff = Vec::with_capacity(expected.rgba.len());
    let mut differing = 0usize;
    for (e, a) in expected.rgba.chunks(4).zip(actual.rgba.chunks(4)) {
        let off = e
            .iter()
            .zip(a)
            .any(|(x, y)| x.abs_diff(*y) > CHANNEL_TOLERANCE);
        if off {
            differing += 1;
            diff.extend_from_slice(&[255, 0, 0, 255]);
        } else {
            diff.extend_from_slice(&[e[0] / 3, e[1] / 3, e[2] / 3, e[3].max(40)]);
        }
    }
    let total = (expected.w * expected.h).max(1) as f64;
    (
        differing as f64 / total,
        Image {
            w: expected.w,
            h: expected.h,
            rgba: diff,
        },
    )
}

/// A running bar, stopped on drop.
struct Bar {
    child: Child,
    socket: PathBuf,
}

impl Drop for Bar {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn start(case: &Path, socket: &Path) -> Bar {
    let child = Command::new(env!("CARGO_BIN_EXE_noren"))
        .arg("-c")
        .arg(case.join("config.jsonc"))
        .arg("-s")
        .arg(case.join("style.css"))
        .env("NOREN_SOCKET", socket)
        .env("NOREN_LOG", "warn")
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("start noren");
    Bar {
        child,
        socket: socket.to_path_buf(),
    }
}

fn screenshot(socket: &Path, out: &Path) -> Option<Image> {
    let ok = Command::new(env!("CARGO_BIN_EXE_noren"))
        .args(["msg", "screenshot"])
        .arg(out)
        .env("NOREN_SOCKET", socket)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?
        .success();
    if ok {
        read_png(out)
    } else {
        None
    }
}

/// Screenshots until two in a row, 400 ms apart, are identical and not empty (scripts have
/// run, nothing animates), or 15 s pass.
fn settled(socket: &Path, out: &Path) -> Image {
    let start = Instant::now();
    let mut last: Option<Image> = None;
    loop {
        std::thread::sleep(Duration::from_millis(400));
        let shot = screenshot(socket, out);
        if let (Some(a), Some(b)) = (&last, &shot) {
            if a.w == b.w && a.h == b.h && a.rgba == b.rgba && a.rgba.iter().any(|&x| x != 0) {
                return shot.unwrap();
            }
        }
        if start.elapsed() > Duration::from_secs(15) {
            return shot.or(last).expect("no screenshot within 15 s");
        }
        if shot.is_some() {
            last = shot;
        }
    }
}

fn config_width(case: &Path) -> f64 {
    let src = std::fs::read_to_string(case.join("config.jsonc")).unwrap();
    let v = noren_config::jsonc::parse(&src).unwrap().0;
    v.get("width")
        .and_then(serde_json::Value::as_f64)
        .expect("golden configs set a width")
}

#[test]
#[ignore = "needs a GUI session: cargo test -p noren --test golden -- --ignored"]
fn golden_images() {
    let golden = root().join("tests/golden");
    let update = std::env::var_os("NOREN_GOLDEN_UPDATE").is_some();
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&golden)
        .expect("tests/golden")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("config.jsonc").is_file())
        .collect();
    cases.sort();
    assert!(!cases.is_empty());
    let mut failures = vec![];
    for case in cases {
        let name = case.file_name().unwrap().to_string_lossy().to_string();
        let out = root().join("target/golden").join(&name);
        std::fs::create_dir_all(&out).unwrap();
        let socket =
            std::env::temp_dir().join(format!("noren-golden-{}-{name}.sock", std::process::id()));
        let bar = start(&case, &socket);
        let actual = settled(&socket, &out.join("actual.png"));
        drop(bar);
        // The config fixes the bar's width in points; the image width gives the scale.
        let scale = (actual.w as f64 / config_width(&case)).round().max(1.0) as u32;
        let expected_path = case.join(format!("expected@{scale}x.png"));
        if update || !expected_path.is_file() {
            write_png(&expected_path, &actual);
            if !update {
                failures.push(format!(
                    "{name}: no golden for @{scale}x; recorded {}",
                    expected_path.display()
                ));
            }
            continue;
        }
        let expected = read_png(&expected_path).expect("read golden");
        if (expected.w, expected.h) != (actual.w, actual.h) {
            failures.push(format!(
                "{name}: {}×{} but the golden is {}×{} (see {})",
                actual.w,
                actual.h,
                expected.w,
                expected.h,
                out.display()
            ));
            continue;
        }
        let (share, diff) = compare(&expected, &actual);
        eprintln!("{name}@{scale}x: {:.3} % of pixels differ", share * 100.0);
        if share > MAX_DIFFERING {
            write_png(&out.join("diff.png"), &diff);
            failures.push(format!(
                "{name}: {:.2} % of pixels differ (limit {:.2} %); see {}",
                share * 100.0,
                MAX_DIFFERING * 100.0,
                out.display()
            ));
        } else {
            let _ = std::fs::remove_file(out.join("actual.png"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn compare_counts_differing_pixels() {
    let img = |px: &[[u8; 4]]| Image {
        w: px.len() as u32,
        h: 1,
        rgba: px.concat(),
    };
    let a = img(&[
        [0, 0, 0, 255],
        [255, 255, 255, 255],
        [10, 10, 10, 255],
        [0, 0, 0, 0],
    ]);
    let b = img(&[
        [0, 0, 0, 255],
        [0, 0, 0, 255],
        [30, 10, 10, 255],
        [0, 0, 0, 0],
    ]);
    let (share, diff) = compare(&a, &b);
    assert_eq!(
        share, 0.25,
        "only the white→black pixel is over the tolerance"
    );
    assert_eq!(&diff.rgba[4..8], &[255, 0, 0, 255]);
}
