Video Editor for Windows
========================

Run "Video Editor.exe". Keep the files in this folder together: the app uses
ffmpeg.exe and ffprobe.exe (and the .dll files next to them) from here to
read and write video.

The first time you run it, Windows may say that it protected your PC, because
the app is not signed. Choose "More info", then "Run anyway".

- Drop videos, photos or music onto the window to add them.
- Projects are saved automatically, in %APPDATA%\video-editor.
- Exported videos go to your Videos folder; "Show folder" opens it.
- If the window does not open, updating the graphics driver usually helps.
  Setting the environment variable EDITOR_RENDERER=glow (or =wgpu) chooses
  how the window is drawn.

FFmpeg
------
This package includes FFmpeg (https://ffmpeg.org), licensed under the GNU
General Public License version 3: see FFmpeg-LICENSE.txt. The source code of
FFmpeg is available from https://ffmpeg.org/download.html.
