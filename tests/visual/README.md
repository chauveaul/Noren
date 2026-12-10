# Visual checks

Configs that exercise one area of the renderer each. Run one and compare by eye:

```sh
cargo run -p noren -- -c tests/visual/paint/config.jsonc -s tests/visual/paint/style.css
```

- `paint/`: box paint. From left to right:
  - Two outer shadows on a translucent background. The shadows must not show through the module.
  - Different border colors per side, split at the corner diagonals.
  - Different and elliptical radii per corner.
  - A repeating 45° stripe gradient.
  - A dashed outline 2 px outside the box.
  - `double`, `groove` and `inset` borders.
  - `font-feature-settings: "zero"`: the module named `custom/0O0` shows slashed zeros.
