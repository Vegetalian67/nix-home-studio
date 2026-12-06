# Application icon

`icon.svg` is the source of truth; the `NNxNN.png` files are rendered from it:

```sh
for size in 16 24 32 48 64 128 256 512; do
  rsvg-convert -w "$size" -h "$size" icon.svg -o "${size}x${size}.png"
done
cp 512x512.png icon.png
```

`icon.svg` places `tux.svg` (the classic Tux artwork) over a blue snowflake on a
white rounded square. `tux.svg` is the Wikimedia Commons `Tux.svg`, itself a
vector version of Larry Ewing's original Tux; Tux was created by Larry Ewing
with The GIMP, and permission to use and modify the image is granted with that
credit. The snowflake is a generic motif, not the official Nix logo. Keep
`tux.svg` next to `icon.svg` when regenerating the PNGs; the packaged icon only
uses the rendered PNGs.

