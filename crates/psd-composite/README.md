# designcraft-psd-composite

Flattens the layers of a PSD or PSB file that `craft-psd` parsed, for any
choice of visible layers, and reads the choices the file's layer comps hold. For programs that place
or preview a layered file and let the user turn layers on and off.

A file stores its flattened picture only for the visibility it was saved with. While that is what
the user wants, show the stored one (`PsdFile::decode_merged`): the program that saved the file
rendered it, effects included.

```rust
let mut visibility = Visibility::saved(&file);      // one choice per record of file.layers()
visibility.set(index, false);                       // or set_by_id, set_many_by_id
let picture = composite(&file, &visibility)?;       // Composite { width, height, color_mode, samples, approximated }
let picture = composite_within(&file, &visibility, Limits::default(), &|| cancelled())?;    // Err(Error::Stopped) once it says so

let comps = LayerComps::read(&file)?;               // comps: [LayerComp { id, name, comment, .. }], last_applied
let visibility = comps.comps[0].visibility(&file).visibility;   // and .damaged: layers whose comp data can't be read
```

`samples` are the file's own: `U8` or `U16`, colour channels then alpha for each pixel, not
multiplied by the alpha, CMYK inverted as stored (the maximum is no ink). No colour is converted;
the profile is `file.icc_profile()`. The document's spot and alpha channels are not part of the result.

## Drawn

- RGB, grayscale and CMYK at 8 and 16 bits per channel. Bitmap, indexed, duotone, multichannel, Lab
  and 32-bit files are `PsdError::Unsupported`, inside this crate's `Error::Psd`.
- Layer pixels at their offsets, with and without a transparency channel. Type, shapes, fills and
  smart objects draw the pixels stored for them; a solid colour fill without pixels is filled when
  its colour is in the file's colour mode.
- Opacity, and Fill opacity, which is part of the blend in eight modes (`craft-fill-blend`). In a
  layer clipped to another it only covers less, in these modes too: PhotoCraft's rule, which no
  measured value confirms, so such a layer is reported.
- Normal, Darken, Multiply, Color Burn, Linear Burn, Darker Color, Lighten, Screen, Color Dodge,
  Linear Dodge, Lighter Color, Overlay, Soft Light, Hard Light, Vivid Light, Linear Light, Pin Light,
  Hard Mix, Difference, Exclusion, Subtract, Divide, Hue, Saturation, Color and Luminosity. In CMYK
  they work on the inks, each on its own. The six that need the whole colour (Hue, Saturation,
  Color, Luminosity, Darker Color, Lighter Color) are close there, not exact, and reported: Hue,
  Saturation and Color keep the black below, Luminosity takes the layer's.
- Masks of layers and groups: the value outside the rectangle, density, disabled masks, and vector
  masks where the file stores them rendered.
- Clipping groups, isolated and pass-through groups. A pass-through group that holds an adjustment
  layer and has layers clipped to it is rendered by itself.
- Type edges at the reference editor's default text blending gamma (1.45). Files don't record that
  setting.

## Reported instead

`Composite::approximated` names each visible layer that is not drawn exactly, with its `Reason`s:
layer effects, adjustment layers, smart filters (whenever they are on), Dissolve (its pattern
differs), unknown blend modes and the six whole-colour modes in CMYK, vector masks without a stored
rendering, feathered or missing masks, layers without stored pixels or without one of their colour
channels, Blend If, knockouts and other advanced blending options, strokes of shapes with layers
clipped to them, artboard backgrounds and frame strokes, damaged layers, and clipped layers with a
Fill below 100% in one of the eight modes above.

A pass-through group with layers clipped to it is reported when it would look different rendered by
itself: when it holds type, another mode than Normal or, in a group inside it, an adjustment layer
with layers clipped to it.

Layers clipped to an adjustment layer are drawn onto what is below it, by its opacity and mask.

`approximations(&file, &visibility, limits, stop)` gives the same list without drawing, from the layers'
settings alone. Pixels or masks that can't be decoded show only when the picture is drawn.

## Limits

Groups may nest 100 deep. Past a limit the result is an error.

**Memory.** Buffers and decoded channels are checked before they are allocated. `Limits::memory`
defaults to `craft-psd`'s decode budget: 4 GiB, 1 GiB on 32-bit targets. The whole canvas is held in
floating point, which sets the largest canvas. About this many megapixels fit, for 8-bit files on
64-bit and 32-bit targets:

| | Layers alone | With a group or clipping group as large as the canvas |
|---|---|---|
| Grayscale | 429, 107 | 238, 59 |
| RGB | 214, 53 | 119, 29 |
| CMYK | 171, 42 | 95, 23 |

Each such group inside another takes as much again. Masks take no more. Layers with ZIP compressed
channels, which 16-bit files usually have, need room for those channels, encoded and decoded. A block
of a layer's settings needs 48 times its length while it is parsed.

A pass-through group that is reported for the layers clipped to it takes three buffers instead of
one, and more inside another, because each level copies all it draws on. For groups as large as the
canvas, in 8-bit RGB:

| Levels of such groups | Buffers besides the canvas | Megapixels that fit |
|---|---|---|
| 1 | 3 | 63, 15 |
| 2 | 6 | 37, 9 |
| 3 | 10 | 23, 5 |

**Time.** There is no limit in this crate, which reads no clock. A small file can claim many layers
on a large canvas, so a program that has to go on calls `composite_within` with a stop check. It is
asked before every step, and once it says `true` the call ends with `Error::Stopped`. A step is a
layer record (or 4096 of its blocks), looking at one layer or group, parsing one block of a visible
layer's settings, opening one channel, decoding about 1 MiB of a channel's rows, or drawing a strip
of about 65,000 pixels; rows are not split. The number of steps grows with the layers times the
strips, however groups are nested, and doubles when a layer turns out to be damaged, because the
picture is then drawn a second time.

A strip is drawn onto every buffer that needs it, at most one for the canvas and one for each group
around the layer. What `craft-psd` does in one call can't be interrupted. The longest is opening a ZIP
compressed channel, which inflates all of it: bounded by the channel's bytes in the file and by its
decoded size, which must fit the memory limit together, plus 1 MiB of padding. Decoding RLE rows is
bounded by their bytes in the file, parsing a block of settings by its own.

The call can therefore go on for a while after the check said `true`. Don't wait for it: leave it to
its thread and drop the result when it comes. Until then it holds its memory, so don't start another
drawing of the same file meanwhile.

A visible layer whose pixels or mask are damaged is left out, as if it were hidden, and reported.

## Where it comes from

The blend formulas, the order in which layers, groups and clipping groups are drawn and the reading
of masks and layer comps come from PhotoCraft, storytold/photocraft `crates/color/src/blend.rs`,
`crates/compose/src/{psblend,composite,cmyk}.rs` and `crates/io/src/{psd_import,comps_map}.rs` at
`bb1eebce58ebcac42ad35cc7394ee339d11a1a2c`, by the PhotoCraft contributors, MIT OR Apache-2.0 like
this repository. The formulas are the ones its layer compositor uses, except for the six whole-colour
modes on CMYK inks: PhotoCraft composites layers in those modes in RGB, and the rule here is the one
its painting tools use on inks (`blend_inks`). The measured values in `tests/it/values.rs` are from
the tests of `psblend.rs`. The buffers, the limits and the report of what is not drawn exactly are
new. PhotoCraft's document model, layer effects, adjustments and caches stay in that app.
