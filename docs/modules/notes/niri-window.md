noren adds `{row}` and `{max_row}`: the focused window's place in its column, and how many
windows the column holds. When a column holds more than one window, the module uses
`format-stacked` (if set) and adds `.stacked`, which shows simple-bar's stack index:

```jsonc
"niri/window": {
    "format": "{title}",
    "format-stacked": "{title}  {row}/{max_row}"
}
```
