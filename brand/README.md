# The areyto mark

The figures are our own drawing, made in the manner of the dancers in Caribbean cave paintings.

- Use the ring for the main mark, one dancer below 48 pixels, and the row for banners.
- Use the `dark` and `light` SVGs on their matching backgrounds. The `mono` SVGs use `currentColor`.
- The `-word` variants include the outlined areyto lettering.

Run `python brand/generate.py` to regenerate the SVGs. Pass `--chrome <executable>` to also render the PNGs at their
delivery sizes in headless Chrome. Run `python brand/generate.py --check` to check the SVG bytes and PNG sizes. Add
`--chrome <executable>` to compare the rendered PNG bytes too, using the same Chrome build.
