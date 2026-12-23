<p align="center">
  <img src="HD_Logo.png" width="250" alt="FastKaraMaker logo">
</p>

<h1 align="center">FastKaraMaker</h1>

A program that helps:
- Creating karaoke videos quickly
- Creating lyric overlays quickly to import into other video editing programs
- Creating .ass files and .srt files

![screenshot1](screenshots/ss1.png)
![screenshot1](screenshots/ss2.png)

# Downloads:
https://github.com/TranThanhDuy1401/FastKaraMaker/releases

# Features
- __Easily Lyrics Timing:__
Set the start and end time of a word by holding record key (default is Space). The longer you hold, the longer the word is. (When it is not the final word of a lyrics line, the word still extends even though you don't hold record key).
- __Syllable Separation:__
Use "/" in lyrics to separate syllables of a word. Example: *beau/ti/ful*
- __Character:__
Character is used to make different colors for lyrics line (for songs with 2 or more singers).
- __Character Indicator:__
Shows an indicator to people know whose lyrics it is. Default is a circle with character's color, this can be changed into a custom image.
- __Countdown Indicator:__
Shows a countdown signal for lyrics lines, usually used for first line or after a break.
- __Manually Adjusting Timing For Lyrics Line:__
You can change start-end time of a lyrics word by hovering on its edge and drag inside the timeline.
- __Speed Change:__
Useful for fast songs. Decrease the speed helps you timing the lyrics better.


# Export
- __Export Video Overlay:__
It should be used when you only want the lyrics overlay, this exports only the lyrics overlay as a video with alpha or video with a Key Color. Suitable for moving the video to another video editor programs. (ProRes 4444 is the best choice)

- __Export Video:__
It should be used when there is an video imported inside the project, this exports both the video and lyrics overlay. Suitable for making the final video file. (H264 MP4 is the best choice)

# Additional Features
- __.ASS Export:__
The program can export .ass file with the right timing for lyrics (maybe 90%). This is tested with Aegisub and some media player programs that support reading .ass file.

- __.SRT Export:__
The core features of this program also helps you create subtitles file also. Usually, this should be use with "line by line" record mode (word by word is still fine, but unnecessary).

- __.LRC Export:__
Nearly like .srt, a file with lyrics and timestamps. There are 2 types: LRC (line by line mode) and Enhanced LRC (word by word mode)

- __.ASS, .SRT, .LRC Import:__

You can also import these types of file to import the lyrics.

- __Right to left reading order__:
The text will swipe from the opposite (right to left) direction, useful for some special languages.

- __Import Video:__
Import video to have it as an background. This must be used with "Export Video" feature. "Export Video Overlay" won't work with projects that have video in it.

- __Import Image:__
Import image to have it as an background.

- __Import Logo Image:__
Same as import image, but the layer of it is on top all of that (video and image), suitable for using as a logo.


# Note
- __Fedora Users:__
Fedora's default `ffmpeg-free` does not include many codecs (H.264, AAC...), so importing videos or exporting may fail. To fix it, enable the [RPM Fusion](https://rpmfusion.org/Configuration) repositories, then replace `ffmpeg-free` with the full `ffmpeg`:

```
sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm https://mirrors.rpmfusion.org/nonfree/fedora/rpmfusion-nonfree-release-$(rpm -E %fedora).noarch.rpm
sudo dnf swap ffmpeg-free ffmpeg --allowerasing
```

Restart FastKaraMaker after that.
