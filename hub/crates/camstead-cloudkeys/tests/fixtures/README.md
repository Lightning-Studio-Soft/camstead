# Test patterns

Synthetic video only (ffmpeg's `testsrc2`), never a camera's picture. Two
seconds at 320×180, 10 fps, a keyframe every second, an access unit
delimiter before each picture, as Annex B (named `.annexb`: the privacy
check refuses `.h264`/`.hevc`, which hold recordings elsewhere):

```sh
ffmpeg -f lavfi -i testsrc2=size=320x180:rate=10 -t 2 -pix_fmt yuv420p -c:v libx265 \
  -x265-params keyint=10:min-keyint=10:scenecut=0:aud=1:repeat-headers=1:bframes=0 -f hevc testsrc2_h265.annexb
ffmpeg -f lavfi -i testsrc2=size=320x180:rate=10 -t 2 -pix_fmt yuv420p -c:v libx264 -profile:v baseline \
  -x264-params keyint=10:min-keyint=10:scenecut=0:aud=1 -f h264 testsrc2_h264.annexb
```

The fake cameras of `camstead-xiaomi` and `camstead-eufy` send them
(`camstead_cloudkeys::testing`, the `testing` feature).
