---
title: Place images, PDFs and text
description: Bring images, PDF pages, Word and plain text files into a DesignCraft document with File, Place.
order: 30
verified: 0.7.1
---

Choose **File**, then **Place…** (Ctrl+D), pick a file, and DesignCraft puts it into your document.

Shortcuts on this page use Ctrl. On macOS, use Cmd instead of Ctrl.

## Steps

1. Open the **File** menu and choose **Place…**.
2. Pick a file. The dialog's **Graphics and text** filter covers the file types below.
3. For an image, DesignCraft places it in the selected empty frame if there is one. The image fills the frame once and keeps its proportions. **Auto-Fit** stays off, so resizing the frame later crops the image instead of scaling it.
4. For a text file, it goes into the insertion point, the selected frame, or a new frame.

## File types

| Kind     | Extensions                                                                      |
|----------|---------------------------------------------------------------------------------|
| Images   | png, jpg, jpeg, gif, webp, tif, tiff, bmp, psd, svg                             |
| Vector   | pdf, ai, eps                                                                    |
| Text     | txt, docx, rtf, md                                                              |
| Table    | xlsx (placed as a table)                                                        |
| Layout   | idml, designcraft (one page's objects, placed as a group)                       |
| Media    | mp4, m4v, mov, webm, mp3, m4a, wav, ogg (placed in a media frame)               |

The same dialog has separate filters for **Graphics**, **Text (Word, RTF, plain, Excel)** and **Video and sound**.

## Place a page of a PDF

1. Choose **File**, then **Place with Import Options…** and pick a PDF.
2. In the **PDF Import Options** dialog, turn the preview to the page you want, or choose **All** or type a **Range** such as `3, 1-2`.
3. Pick a box in **Crop to:**. The choices are **Bounding Box (Visible Layers Only)**, **Bounding Box (All Layers)**, **Crop**, **Trim**, **Bleed**, **Art** and **Media**.
4. Click **OK**. Several pages load the place cursor; click once for each.

**File**, then **Place…** places the first page without asking. To be asked every time, turn on **File**, **Place Options**, **Show Import Options**.

## Place Word or RTF text with your styles

**File**, then **Place with Import Options…** (Ctrl+Shift+D) opens an **Import Options** dialog for `.docx` and `.rtf` files, where you can map the file's styles to your document's styles before the text lands. For pictures, PDFs and layout documents it opens the options of their format, such as the pages and the crop of a PDF. A file whose format has no options is placed straight away. To be asked for every file you place, turn on **File**, **Place Options**, **Show Import Options**.

## If a file cannot be placed

DesignCraft shows an alert when a file cannot be opened or placed. Ask in [Discord](https://discord.gg/artcraft) or see [Report a problem](../troubleshooting/get-help.md).
