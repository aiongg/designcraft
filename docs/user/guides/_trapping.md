---
title: Trap touching colors
description: Print separations with traps, and choose what happens where objects touch photos and 1-bit images.
order: 51
---

When two printing plates don't line up exactly, a thin line of paper can show between two colors that touch. A trap closes the gap: the lighter color runs a little into the darker one.

Ask your print provider first. They may trap your file themselves.

## Print with traps

1. Choose **File > Print** and open **Output**.
2. Set **Color** to **Separations**.
3. Set **Trapping** to **Application Built-In**.

Tick **Show Trapping Checklist** to see what to look at before you print. Only separations are trapped, never composite prints or exported PDFs.

To see the traps first, choose **Show Traps** in the panel menu of **Window > Output > Separations Preview** and zoom in.

## Change the traps

Open **Window > Output > Trap Presets**, select a preset and choose **Preset Options** in the panel menu. Pages without a preset of their own use **[Default]**. **Assign Trap Preset**, in the same menu, gives pages another one.

## Images

These options of a trap preset are for placed images:

- **Trap Placement:** where the trap goes between an object and an image. **Center** puts half on each side, **Choke** runs the object into the image, **Spread** runs the image into the object, and **Neutral Density** runs the lighter color into the darker one.
- **Trap Objects To Images:** traps where an object touches an image.
- **Trap Images To Images:** traps where two images touch.
- **Trap Images Internally:** traps between the colors inside an image. It is off at first, because it can spoil a photo.
- **Trap 1-Bit Images:** traps around 1-bit images, where every pixel is either ink or nothing. They don't use **Trap Placement**, and the option doesn't reach 1-bit images inside a placed PDF.

Some things on the page count as objects, not as images, so the image options change nothing between them and other objects:

- Text and shapes on an image.
- An image of one flat color, unless it is a 1-bit image. Some shadows are made this way.
