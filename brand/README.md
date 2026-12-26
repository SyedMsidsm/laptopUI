# Quanta logo files

The logo is a ring of light with one green dot: the first light as an eclipse ends.

## Which file to use

| You need | Use |
| --- | --- |
| Logo with the name | `logo/quanta-logo-on-dark.svg`, `logo/quanta-logo-on-light.svg` |
| Logo with the name below | `logo/quanta-logo-stacked-on-dark.svg`, `logo/quanta-logo-stacked-on-light.svg` |
| Only the symbol | `logo/quanta-symbol-on-dark.svg`, `logo/quanta-symbol-on-light.svg` |
| Only the symbol, 40 px or smaller | `logo/quanta-symbol-small-on-dark.svg`, `logo/quanta-symbol-small-on-light.svg` |
| One colour, for print or busy photos | The files ending in `-black` and `-white` |
| A PNG instead of an SVG | `logo/png/` |
| Windows app icon | `icons/quanta.ico` |
| Small icon beside the Windows clock | `icons/quanta-tray-on-dark.ico`, `icons/quanta-tray-on-light.ico` |
| Top of the GitHub page | `github/header.svg` (moves), `github/header.png` (still) |
| Picture shown when the link is shared | `github/social-preview.png` |

"On dark" is for dark backgrounds. "On light" is for white and light backgrounds.

## Colours

| Name | HEX | RGB | Use it for |
| --- | --- | --- | --- |
| Space | `#050607` | 5, 6, 7 | Background. Ring and word on white |
| Starlight | `#F3F5F4` | 243, 245, 244 | Ring and word on dark |
| Quanta green | `#39FF5A` | 57, 255, 90 | The dot on dark |
| Leaf green | `#0FA63F` | 15, 166, 63 | The dot on white |

Leaf green is too light for small text on white (contrast 3.2 to 1). Use Space for text.

## Rules

- Keep empty space around the logo, at least as wide as the green dot.
- Smallest width: 100 px with the name, 72 px with the name below, 16 px for the symbol.
- On a busy photo, use the one-colour version.
- Do not stretch or tilt it, change its colours, move the dot, or add a shadow or an outline.
- Do not type the name in another font. Use the files.

## Add the header to the GitHub page

Put this at the top of the main `README.md`:

```html
<p align="center">
  <img src="brand/github/header.svg" alt="Quanta" width="100%">
</p>
```

The stars drift slowly and the green dot goes round the ring once. Where moving pictures are turned off, the header stays still.

For the share picture, open the repository's Settings, then General, then Social preview, and upload `github/social-preview.png`.
