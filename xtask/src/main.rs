//! Release tooling (NORE-487): builds, lays out, signs, packages and notarizes Noren.app.
//! Standard library only; it drives `cargo`, `lipo`, `actool`, `codesign`, `ditto`, `hdiutil`,
//! `notarytool` and `stapler`.
//!
//! ```text
//! cargo xtask bundle [--universal] [--sign local|adhoc|developer-id] [--install]
//! cargo xtask dist   [--universal] [--sign …] [--notarize]  # bundle, then the zip and DMG
//! cargo xtask notarize <file.zip|file.dmg|Noren.app> # notarytool + stapler (CI)
//! cargo xtask dr [Noren.app]                        # print the designated requirement
//! ```
//!
//! Signing (`--sign`, default `local`):
//! - `local`: the self-signed "Noren Local Signing" certificate when the keychain has it
//!   (`scripts/signing-cert.sh`), else ad hoc. Its designated requirement is stable across
//!   builds, so macOS keeps the permissions you granted (docs/security.md).
//! - `adhoc`: `-`; every build looks new to TCC.
//! - `developer-id`: `$NOREN_SIGN_IDENTITY` ("Developer ID Application: …"), hardened runtime,
//!   `packaging/noren.entitlements`, secure timestamp: what notarization needs.
//!
//! `NOREN_HARDENED=1` adds the hardened runtime and entitlements to the other modes too.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const BUNDLE_ID: &str = "io.github.chauveaul.noren";
const LOCAL_IDENTITY: &str = "Noren Local Signing";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("bundle") => bundle(&Opts::parse(&args[1..])).map(|_| ()),
        Some("dist") => dist(&Opts::parse(&args[1..])),
        Some("notarize") => match args.get(1) {
            Some(f) => notarize(Path::new(f)),
            None => Err("usage: cargo xtask notarize <file>".into()),
        },
        Some("dr") => designated_requirement(Path::new(
            args.get(1).map_or("target/Noren.app", String::as_str),
        ))
        .map(|dr| println!("{dr}")),
        _ => Err("usage: cargo xtask bundle|dist|notarize|dr (see xtask/src/main.rs)".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Local,
    Adhoc,
    DeveloperId,
}

#[derive(Debug, Clone)]
struct Opts {
    universal: bool,
    sign: Sign,
    install: bool,
    /// dist: notarize and staple the app before packaging it, then the DMG.
    notarize: bool,
}

impl Opts {
    fn parse(args: &[String]) -> Opts {
        let mut o = Opts {
            universal: false,
            sign: Sign::Local,
            install: false,
            notarize: false,
        };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--universal" => o.universal = true,
                "--install" => o.install = true,
                "--notarize" => o.notarize = true,
                "--sign" => {
                    o.sign = match it.next().map(String::as_str) {
                        Some("adhoc") => Sign::Adhoc,
                        Some("developer-id") => Sign::DeveloperId,
                        _ => Sign::Local,
                    }
                }
                other => eprintln!("xtask: ignoring {other}"),
            }
        }
        o
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace")
        .to_path_buf()
}

fn run(cmd: &mut Command) -> Result<()> {
    let shown = format!("{cmd:?}");
    let status = cmd.status().map_err(|e| format!("{shown}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{shown} failed ({status})"))
    }
}

fn output(cmd: &mut Command) -> Result<String> {
    let shown = format!("{cmd:?}");
    let out = cmd.output().map_err(|e| format!("{shown}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{shown} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The workspace version (`[workspace.package] version`).
fn version() -> Result<String> {
    let toml = std::fs::read_to_string(root().join("Cargo.toml")).map_err(|e| e.to_string())?;
    toml.lines()
        .find_map(|l| {
            l.strip_prefix("version = \"")
                .and_then(|v| v.strip_suffix('"'))
        })
        .map(str::to_string)
        .ok_or_else(|| "no version in Cargo.toml".into())
}

/// The release binary: one architecture, or both joined with lipo.
fn build(universal: bool) -> Result<PathBuf> {
    let root = root();
    if !universal {
        run(Command::new("cargo")
            .args(["build", "--release", "-p", "noren"])
            .current_dir(&root))?;
        return Ok(root.join("target/release/noren"));
    }
    let targets = ["aarch64-apple-darwin", "x86_64-apple-darwin"];
    for t in targets {
        run(Command::new("cargo")
            .args(["build", "--release", "-p", "noren", "--target", t])
            .current_dir(&root))?;
    }
    let out = root.join("target/universal/noren");
    std::fs::create_dir_all(out.parent().unwrap()).map_err(|e| e.to_string())?;
    run(Command::new("lipo")
        .arg("-create")
        .arg("-output")
        .arg(&out)
        .args(
            targets
                .iter()
                .map(|t| root.join(format!("target/{t}/release/noren"))),
        ))?;
    Ok(out)
}

/// Builds target/Noren.app. Returns its path.
fn bundle(o: &Opts) -> Result<PathBuf> {
    let root = root();
    let version = version()?;
    let binary = build(o.universal)?;
    let app = root.join("target/Noren.app");
    let _ = std::fs::remove_dir_all(&app);
    let macos = app.join("Contents/MacOS");
    let resources = app.join("Contents/Resources");
    for d in [&macos, &resources] {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::copy(&binary, macos.join("noren")).map_err(|e| e.to_string())?;
    let plist = std::fs::read_to_string(root.join("packaging/Info.plist"))
        .map_err(|e| e.to_string())?
        .replace(
            "@SHORT_VERSION@",
            version.split('-').next().unwrap_or(&version),
        )
        .replace("@VERSION@", &version);
    std::fs::write(app.join("Contents/Info.plist"), plist).map_err(|e| e.to_string())?;
    icons(&resources)?;
    man_pages(&macos.join("noren"), &resources.join("man"))?;
    sign(&app, o.sign)?;
    println!(
        "built {} ({version}, {}, {})",
        app.display(),
        if o.universal {
            "universal"
        } else {
            std::env::consts::ARCH
        },
        match o.sign {
            Sign::Local if has_identity(LOCAL_IDENTITY) => "signed with Noren Local Signing",
            Sign::Local | Sign::Adhoc => "ad-hoc signed",
            Sign::DeveloperId => "Developer ID, hardened",
        }
    );
    if o.install {
        let home = std::env::var("HOME").map_err(|e| e.to_string())?;
        let dest = Path::new(&home).join("Applications/Noren.app");
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
        run(Command::new("ditto").arg(&app).arg(&dest))?;
        println!(
            "installed {} (start it with: open -a Noren)",
            dest.display()
        );
    }
    Ok(app)
}

/// Noren.icns for every macOS, plus Assets.car from the layered Noren.icon (macOS 26's
/// Liquid Glass icons) when Xcode's actool is there.
fn icons(resources: &Path) -> Result<()> {
    let icon = root().join("packaging/icon");
    std::fs::copy(icon.join("Noren.icns"), resources.join("Noren.icns"))
        .map_err(|e| e.to_string())?;
    let tmp = std::env::temp_dir().join(format!("noren-actool-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);
    let compiled = Command::new("xcrun")
        .args(["actool"])
        .arg(icon.join("Noren.icon"))
        .arg("--compile")
        .arg(&tmp)
        .args([
            "--platform",
            "macosx",
            "--minimum-deployment-target",
            "13.0",
            "--app-icon",
            "Noren",
            "--output-partial-info-plist",
        ])
        .arg(tmp.join("partial.plist"))
        .output()
        .is_ok_and(|o| o.status.success());
    if compiled && tmp.join("Assets.car").is_file() {
        std::fs::copy(tmp.join("Assets.car"), resources.join("Assets.car"))
            .map_err(|e| e.to_string())?;
    } else {
        eprintln!("xtask: actool unavailable; Noren.icns only");
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

/// The man pages (NORE-510): noren(1) and its subcommands from the binary's own CLI
/// definition, noren(5) from packaging/man (scripts/gen-docs.py). The cask links them.
fn man_pages(binary: &Path, dir: &Path) -> Result<()> {
    run(Command::new(binary).arg("man").arg(dir))?;
    let _ = std::fs::remove_file(dir.join("cli.md"));
    std::fs::copy(root().join("packaging/man/noren.5"), dir.join("noren.5"))
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn has_identity(name: &str) -> bool {
    Command::new("security")
        .args(["find-certificate", "-c", name])
        .output()
        .is_ok_and(|o| o.status.success())
}

fn sign(app: &Path, how: Sign) -> Result<()> {
    let hardened =
        how == Sign::DeveloperId || std::env::var("NOREN_HARDENED").is_ok_and(|v| v == "1");
    let identity = match how {
        Sign::DeveloperId => std::env::var("NOREN_SIGN_IDENTITY")
            .map_err(|_| "--sign developer-id needs NOREN_SIGN_IDENTITY")?,
        Sign::Local if has_identity(LOCAL_IDENTITY) => LOCAL_IDENTITY.to_string(),
        Sign::Local | Sign::Adhoc => "-".to_string(),
    };
    let mut cmd = Command::new("codesign");
    cmd.args(["--force", "--sign", &identity]);
    if hardened {
        cmd.args(["--options", "runtime", "--entitlements"])
            .arg(root().join("packaging/noren.entitlements"));
    }
    if how == Sign::DeveloperId {
        cmd.arg("--timestamp");
    }
    run(cmd.arg(app))?;
    run(Command::new("codesign")
        .args(["--verify", "--strict"])
        .arg(app))
}

/// `bundle`, then `noren_<v>_darwin_<arch>.app.zip` (what the cask installs) and
/// `Noren-<v>.dmg` (drag to Applications) in target/dist.
fn dist(o: &Opts) -> Result<()> {
    let app = bundle(o)?;
    if o.notarize {
        // Staple the app first, so the zip and the DMG both carry the ticket.
        notarize(&app)?;
    }
    let version = version()?;
    let arch = if o.universal { "universal" } else { "arm64" };
    let dist = root().join("target/dist");
    let _ = std::fs::remove_dir_all(&dist);
    std::fs::create_dir_all(&dist).map_err(|e| e.to_string())?;
    let zip = dist.join(format!("noren_{version}_darwin_{arch}.app.zip"));
    run(Command::new("ditto")
        .args(["-c", "-k", "--keepParent"])
        .arg(&app)
        .arg(&zip))?;
    // A staging folder with the app and an Applications link: the usual drag-to-install DMG.
    let stage = dist.join("dmg");
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    run(Command::new("ditto").arg(&app).arg(stage.join("Noren.app")))?;
    std::os::unix::fs::symlink("/Applications", stage.join("Applications"))
        .map_err(|e| e.to_string())?;
    let dmg = dist.join(format!("Noren-{version}.dmg"));
    run(Command::new("hdiutil")
        .args([
            "create", "-quiet", "-volname", "Noren", "-fs", "HFS+", "-format", "UDZO", "-ov",
        ])
        .arg("-srcfolder")
        .arg(&stage)
        .arg(&dmg))?;
    std::fs::remove_dir_all(&stage).map_err(|e| e.to_string())?;
    if o.sign == Sign::DeveloperId {
        sign_file(&dmg)?;
    }
    if o.notarize {
        notarize(&dmg)?;
    }
    for f in [&zip, &dmg] {
        let sum = output(Command::new("shasum").args(["-a", "256"]).arg(f))?;
        println!(
            "{}",
            sum.trim().replace(&format!("{}/", dist.display()), "")
        );
    }
    Ok(())
}

fn sign_file(f: &Path) -> Result<()> {
    let identity = std::env::var("NOREN_SIGN_IDENTITY").map_err(|_| "no NOREN_SIGN_IDENTITY")?;
    run(Command::new("codesign")
        .args(["--force", "--timestamp", "--sign", &identity])
        .arg(f))
}

/// Submits to Apple's notary service with an App Store Connect API key
/// (`NOTARY_KEY_PATH`, `NOTARY_KEY_ID`, `NOTARY_ISSUER`), waits, and staples the ticket.
/// A zip can't be stapled: staple the app inside and zip again (the release workflow does).
fn notarize(file: &Path) -> Result<()> {
    let var = |k: &str| std::env::var(k).map_err(|_| format!("notarize needs {k}"));
    let (key, id, issuer) = (
        var("NOTARY_KEY_PATH")?,
        var("NOTARY_KEY_ID")?,
        var("NOTARY_ISSUER")?,
    );
    let submit = if file.extension().is_some_and(|e| e == "app") {
        // notarytool takes zips, DMGs and pkgs.
        let zip = file.with_extension("notarize.zip");
        run(Command::new("ditto")
            .args(["-c", "-k", "--keepParent"])
            .arg(file)
            .arg(&zip))?;
        zip
    } else {
        file.to_path_buf()
    };
    run(Command::new("xcrun")
        .args(["notarytool", "submit"])
        .arg(&submit)
        .args([
            "--key", &key, "--key-id", &id, "--issuer", &issuer, "--wait",
        ]))?;
    if submit != file {
        let _ = std::fs::remove_file(&submit);
    }
    if file.extension().is_some_and(|e| e == "app" || e == "dmg") {
        run(Command::new("xcrun").args(["stapler", "staple"]).arg(file))?;
    }
    Ok(())
}

/// The app's designated requirement: what TCC remembers a grant by (NORE-493). It must stay
/// the same from one build to the next for permissions to survive an update.
fn designated_requirement(app: &Path) -> Result<String> {
    let out = Command::new("codesign")
        .args(["-d", "-r-"])
        .arg(app)
        .output()
        .map_err(|e| e.to_string())?;
    // codesign prints the requirement on stdout or stderr depending on the version.
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    text.lines()
        .find_map(|l| l.strip_prefix("designated => "))
        .map(str::to_string)
        .filter(|dr| dr.contains(BUNDLE_ID) || dr.contains("cdhash"))
        .ok_or_else(|| format!("no designated requirement in: {text}"))
}
