---
title: Overprint colors
description: Print one ink over another instead of knocking it out, for an object, a style, a spot color or the footnote rule.
order: 50
---

Normally an object removes the colors underneath it. Set to overprint, its ink prints over them instead.

Ask your print provider before you set overprint by hand. It affects automatic trapping.

## Set overprint

- **One object:** select it, open the **Attributes** panel and tick **Overprint Fill**, **Overprint Stroke** or **Overprint Gap**.
- **Every object with a style:** open **Object Style Options** and tick the same boxes in **Basic Attributes**. A style shows them only for the fill or stroke it includes.
- **A varnish, foil or other spot color:** open **Swatch Options** for the swatch and tick **Overprint**. Everything in that color overprints, tints of it included, and an object can't turn it off. Only spot colors have this setting.
- **A paragraph rule, shading or border:** use the overprint boxes in the paragraph's options.
- **The line above footnotes:** open **Document Footnote Options**, choose **Layout** and tick **Overprint Stroke**.

100% **[Black]** overprints by itself while **Overprint [Black] Swatch at 100%** is on in the preferences.

## Check it

Turn on **View > Overprint Preview** to see how the inks mix. To see it on paper, print with a composite color and tick **Simulate Overprint** under **Output**. Spot colors then print as process colors and varnishes don't show, so don't use it for separations or final production.

**[Paper]** or white set to overprint disappears in print, and Preflight warns about it.

## When to use it

- To mix colors, to close the gap between spot colors that share no ink, or to simulate a trap.
- For large black areas, use a rich black. 100% black set to overprint can let the inks underneath show through.
- For a trap on a process stroke, use a CMYK stroke with the higher value of each ink, aligned outside the path.
- For a trap between spot colors, put the lighter color on the stroke and overprint it.

## What files keep

- **PDF:** overprint is written to the file. PDF/A and sRGB output leave it out, and the export says so.
- **IDML:** a color has no overprint setting there. DesignCraft writes it on the objects that use the swatch instead, so the page prints the same, but the swatch doesn't have the setting when you open the file again.
