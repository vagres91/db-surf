# Changes

## v0.6.3

Websites look as their makers drew them.

- Surf no longer turns light websites dark by repainting them. That forced dark look broke pages: parts stayed black or never drew, and it made pages slower. Sites that have a dark look of their own still use it with Surf's dark theme.

## v0.6.2

Videos keep playing, however many tabs you open.

- On Linux, videos are now decoded by the processor. The graphics card's decoders (VA-API, Vulkan, NVIDIA) made videos stop on a spinning loader after a few tabs on many computers, older Intel graphics among them: the first video played, new ones did not until Surf was restarted.
- Settings, Video: "Decode videos on the graphics card" turns them back on, for computers where they work well. It takes effect the next time Surf starts.

## v0.6.1

Videos play again: a fix focused on the player.

- Sites that stream with HLS or DASH (RuTube and many others) no longer get stuck on a spinning loader. Many of them take Surf for Safari and hand the video an HLS address straight away; Surf now turns on WebKit's own HLS and DASH playback, so those streams play.
- The ad and tracker blocker never blocks the video or sound a page plays itself. Ad scripts and trackers around the player are still blocked.
- Media Source, media capabilities and WebGL are switched on explicitly for every page.
- Linux package: the GStreamer codecs Surf needs for video (plugins good, bad and libav) are now required, not only recommended, so installing Surf always brings them. Without them no H.264 video plays at all.
