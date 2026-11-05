# The Z10 core's typefaces

The typefaces the Z10's art draws its legends in, for Ectomatter to set them anew (the Key lab's Legends section).

- `BarlowSemiCondensed-SemiBold.ttf`: Barlow Semi Condensed SemiBold, by The Barlow Project Authors, under the SIL Open Font License 1.1 (`OFL.txt`).
- `Z10Symbols-Bold.ttf`: the signs Barlow lacks (▲ ◀ ▶ ▼ ⊞ ≡), cut from DejaVu Sans Bold 2.37 and renamed, as its license asks of a changed font (`DejaVu-LICENSE.txt`). Built by `tools/z10-art/print.py fonts`.

The screen's own typefaces, which the Z10's description names (`device.json`, `screens`): the dots of each character, a byte a column, as JSON.

- `Z10Screen.json`: the letters the keyboard's firmware draws on its screen, eight columns of eight dots a character, the top dot in the byte's highest bit. Read from the firmware; Ectonomic's own, under the core's license.
- `AdafruitGFX-5x7.json`: the 5 by 7 letters of Adafruit's GFX library (`glcdfont.c`, BSD-2-Clause, `LICENSES/BSD-2-Clause.txt`), which the picture of the keyboard draws its screen in, five columns of seven dots, the top dot in the byte's lowest bit.
