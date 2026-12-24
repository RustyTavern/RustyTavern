# SPDX-License-Identifier: AGPL-3.0-or-later
# Joins frames from readme-media.mjs into one GIF: desktop frames fill the
# canvas, phone frames sit on it at full height. Usage: readme-gif.py out.gif frame...
import sys
from PIL import Image, ImageDraw

W, H = 800, 500
out, *paths = sys.argv[1:]
frames = []
for p in paths:
    shot = Image.open(p).convert('RGB')
    canvas = Image.new('RGB', (W, H), (21, 23, 29))
    if p.endswith('-phone.png'):
        s = shot.resize((round(shot.width * H / shot.height), H), Image.LANCZOS)
        canvas.paste(s, ((W - s.width) // 2, 0))
        label = 'Phone: the reply is finished'
    else:
        s = shot.resize((W, round(shot.height * W / shot.width)), Image.LANCZOS)
        canvas.paste(s, (0, 0))
        label = 'Desktop: reply streaming'
    d = ImageDraw.Draw(canvas)
    d.rectangle((0, H - 26, W, H), fill=(21, 23, 29))
    d.text((10, H - 19), label, fill=(122, 162, 247))
    frames.append(canvas.quantize(colors=96, method=Image.MEDIANCUT))
dur = [900 if i == 0 else 600 for i in range(len(frames))]
dur[-1] = 3000
frames[0].save(out, save_all=True, append_images=frames[1:], duration=dur, loop=0, optimize=True)
