# Changes

## v0.6.1

Videos play again: a fix focused on the player.

- Sites that stream with HLS or DASH (RuTube and many others) no longer get stuck on a spinning loader. Many of them take Surf for Safari and hand the video an HLS address straight away; Surf now turns on WebKit's own HLS and DASH playback, so those streams play.
- The ad and tracker blocker never blocks the video or sound a page plays itself. Ad scripts and trackers around the player are still blocked.
- Media Source, media capabilities and WebGL are switched on explicitly for every page.
- Linux package: the GStreamer codecs Surf needs for video (plugins good, bad and libav) are now required, not only recommended, so installing Surf always brings them. Without them no H.264 video plays at all.
