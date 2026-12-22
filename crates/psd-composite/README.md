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

let comps = LayerComps::read(&file)?;               // comps: [LayerComp { id, name, comment, .. }], last_applied
let visibility = comps.comps[0].visibility(&file).visibility;   // and .damaged: layers whose comp data can't be read
```

`samples` are the file's own: `U8` or `U16`, colour channels then alpha for each pixel, not
multiplied by the alpha, CMYK inverted as stored (the maximum is no ink). No colour is converted;
the profile is `file.icc_profile()`. The document's spot and alpha channels are not part of the result.

## Drawn

- RGB, grayscale and CMYK at 8 and 16 bits per channel. Bitmap, indexed, duotone, multichannel, Lab
  and 32-bit files are `PsdError::Unsupported`.
- Layer pixels at their offsets, with and without a transparency channel. Type, shapes, fills and
  smart objects draw the pixels stored for them; a solid colour fill without pixels is filled when
  its colour is in the file's colour mode.
- Opacity, and Fill opacity, which is part of the blend in eight modes (`craft-fill-blend`).
- Normal, Darken, Multiply, Color Burn, Linear Burn, Darker Color, Lighten, Screen, Color Dodge,
  Linear Dodge, Lighter Color, Overlay, Soft Light, Hard Light, Vivid Light, Linear Light, Pin Light,
  Hard Mix, Difference, Exclusion, Subtract, Divide, Hue, Saturation, Color and Luminosity. In CMYK
  they work on the inks, each on its own. The six that need the whole colour (Hue, Saturation,
  Color, Luminosity, Darker Color, Lighter Color) are close there, not exact, and reported: Hue,
  Saturation and Color keep the black below, Luminosity takes the layer's.
- Masks of layers and groups: the value outside the rectangle, density, disabled masks, and vector
  masks where the file stores them rendered.
- Clipping groups, isolated and pass-through groups.
- Type edges at the reference editor's default text blending gamma (1.45). Files don't record that
  setting.

## Reported instead

`Composite::approximated` names each visible layer that is not drawn exactly, with its `Reason`s:
layer effects, adjustment layers, smart filters (whenever they are on), Dissolve (its pattern
differs), unknown blend modes and the six whole-colour modes in CMYK, vector masks without a stored
rendering, feathered or missing masks, layers without stored pixels, Blend If, knockouts and other
advanced blending options, strokes of shapes with layers clipped to them, artboard backgrounds and
frame strokes, damaged layers, and layers clipped to a pass-through group that holds other modes
than Normal, type, or an adjustment layer with layers clipped to it.

Layers clipped to an adjustment layer are drawn onto what is below it, by its opacity and mask.

## Limits

Groups may nest 100 deep. Past a limit the result is an error.

**Memory.** Buffers and decoded channels are checked before they are allocated. `Limits::memory`
defaults to `craft-psd`'s decode budget: 4 GiB, 1 GiB on 32-bit targets. The whole canvas is held in
floating point, which sets the largest canvas. About this many megapixels fit, for 8-bit files on
64-bit and 32-bit targets:

| | Layers alone, masked or not | With a group or clipping group as large as the canvas | And a mask on it |
|---|---|---|---|
| Grayscale | 429, 107 | 238, 59 | 195, 48 |
| RGB | 214, 53 | 119, 29 | 107, 26 |
| CMYK | 171, 42 | 95, 23 | 87, 21 |

Each such group inside another takes as much again. A pass-through group with layers clipped to it
that does not blend Normal throughout takes three such buffers, and more inside another. Layers with
ZIP compressed channels, which 16-bit files usually have, need room for their decoded channels.

**Work.** Every byte read and every sample computed is charged before it is done, at a weight close
to what it costs: encoded bytes that hold nothing, samples beside the canvas and type edges, which
cost most, too. One unit is about a tenth of a nanosecond of one core of a present desktop processor.
The weights are in `src/cost.rs`. They are estimates, not measurements.

The default of 2,000,000,000,000 allows 300 layers that each cover half of a 40 megapixel canvas,
with masks, in 8-bit RGB. By the same estimate that file takes about two and a half minutes on one
core, and no file more than about three and a half; twice that when a layer turns out to be damaged,
because the picture is then drawn a second time with the same allowance. In 16 bits with ZIP
compression about 125 such layers fit. Pass a lower limit where nobody waits that long.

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
