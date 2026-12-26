"""Writes the projects that are open in the pictures for Google Play.

    python3 demo.py <folder with the media, as the app sees it> <where to>
"""
import json
import os
import sys

media, out = sys.argv[1:3]
last = 100


def new_id():
    global last
    last += 1
    return last


def clip(name, seconds, until=None, transition="None"):
    return dict(id=new_id(), path=f"{media}/{name}.mp4", kind="Video", src_width=720, src_height=1280,
                src_duration=seconds, has_audio=False, start=0.0, end=until or seconds, speed=1.0, fit="Fill",
                filter="None", volume=1.0, transition=dict(kind=transition, duration=0.5))


def text(what, start, duration, y, size, **look):
    return dict(id=new_id(), text=what, start=start, duration=duration, x=0.5, y=y, size=size,
                **{**dict(font="Bold", color=[255, 255, 255]), **look})


def caption(line, start, duration):
    """A line whose words light up one after the other."""
    words = line.split()
    letters = sum(len(w) + 2 for w in words)
    times, so_far = [], 0
    for w in words:
        times.append(round(so_far * duration * 0.92 / letters, 2))
        so_far += len(w) + 2
    return text(line, start, duration, 0.80, 0.042, caption=True, spoken="Box", spoken_color=[250, 204, 21],
                words=times, outline=0.45, outline_color=[0, 0, 0], background=False)


def save(name, number, clips, texts=(), filters=(), audio=()):
    project = dict(name=name, settings=dict(resolution="K1", orientation="Portrait", fps=30), clips=clips,
                   texts=list(texts), audio=list(audio), overlays=[], shapes=[], filters=list(filters), library=[],
                   next_id=5000)
    with open(os.path.join(out, f"{number}.json"), "w") as f:
        json.dump(project, f)


os.makedirs(out, exist_ok=True)
save("City lights", 1, [clip("city", 5.0), clip("aurora", 6.0, 3.0)])
save("Night sky", 2, [clip("aurora", 6.0), clip("hills", 5.0)])
# Short: this one is exported in the recording.
save("Morning walk", 3, [clip("hills", 5.0, 2.5), clip("sea", 6.0, 2.5, "CrossFade")])
save("Golden hour", 4,
     [clip("hills", 5.0, 4.5), clip("sea", 6.0, 5.5, "CrossFade"), clip("city", 5.0, 4.0, "Zoom"),
      clip("aurora", 6.0, 6.0, "CrossFade")],
     [text("golden\nhour", 0.3, 3.6, 0.30, 0.105, font="Script", glow=0.35, glow_color=[255, 170, 80],
           anim=dict(enter="Fade", exit="Fade", seconds=0.6)),
      caption("We got up before the sun", 0.6, 2.2),
      caption("to watch the mist go", 2.9, 1.6),
      caption("and stayed until the evening", 5.0, 2.4),
      caption("came over the sea", 7.5, 1.8),
      caption("Then the city lit up", 10.0, 2.2),
      caption("and the sky did too", 13.6, 2.4)],
     [dict(id=new_id(), filter="Golden", strength=0.8, start=0.0, duration=4.5),
      dict(id=new_id(), filter="None", effect="Glow", strength=0.6, start=9.6, duration=4.0)],
     [dict(id=new_id(), path=f"{media}/tune.m4a", src_duration=24.0, start=0.0, src_in=0.0, src_out=18.5,
           volume=0.8, fade_in=0.0, fade_out=1.0)])
