# ONVIF v2: events from items, presets, the codec switch (2026-10-18)

ADR 0051. The ONVIF driver (`hub/crates/camstead-onvif`) reads what other
brands report, serves presets and the home position, offers H.264 to a
camera that sends H.265, talks through the back-channel, and logs in the
way Hikvision, Dahua and Profile T cameras want without locking anything
out. No real camera of these brands was used: the checks run against
replies in the specs' shapes, a fake ONVIF camera and the virtual ONVIF
device. The test E1 Pro was not touched.

## How it was checked

| # | What | Command | Result |
|---|---|---|---|
| 1 | Unit tests on SOAP replies (the E1 Pro's recorded ones, Media 2 profiles and encoder options, Tapo's event properties, other brands' messages, presets, GetServices, Digest per RFC 7616, POSIX zones) | `cd hub && cargo test -p camstead-onvif --lib` | 36 passed |
| 2 | The driver against a fake ONVIF camera (`tests/support/fake_onvif.rs`): every login checked, WS-Security on a clock an hour ahead, HTTP Digest | `cargo test -p camstead-onvif --test fake_camera` | 5 passed |
| 3 | The codec routes with a fake driver (roles, a switch, the camera read again 5 s later, `409` after) | `cargo test -p camstead-hub --test codec` | 2 passed |
| 4 | A fresh hub with the fake camera in front of a test pattern | `nix develop .#rust -c docs/qa/2026-10-18-onvif-v2/fake_camera_qa.sh <out>` | [`results-fake.txt`](results-fake.txt) |
| 5 | The virtual ONVIF device (daniela-hase/onvif-server, H.264, no PTZ or events) through the driver and a fresh hub, with the new reads | `nix develop .#rust -c docs/qa/2026-10-12-onvif/virtual_onvif_qa.sh ~/dev/onvif-virtual/src <out>` | [`results-virtual.txt`](results-virtual.txt) |
| 6 | The app's row and sheet, and a home-only guard (7 tests in `codec_switch_test.dart`, goldens below) | `cd app && make check` | `No issues found!`, `+1977: All tests passed!` |
| 7 | Everything in the hub workspace | `cd hub && make check` | fmt, clippy `-D warnings`, 783 tests passed (3 ignored) |

### The fake camera through a fresh hub (4)

| # | Check | Result |
|---|---|---|
| 1 | Added as `onvif` by address, Digest and a clock an hour ahead | model "Fakecam FC-1"; PTZ with presets and guard; detections motion, person, vehicle, pet (from `GetEventProperties`, the camera saying it has no pull point); `codecSwitch` |
| 2 | Streams from Media 2's addresses | main 2560×1440 and sub 640×360, said to be H.265 |
| 3 | `GET …/codec`, then `PUT {"codec":"h264"}` | `canSwitch` true, then both encoders H.264, `canSwitch` false; the camera read again 8 s after the switch (5 s to settle, then the read), `codecSwitch` gone, `409` on the next read |
| 4 | Presets: list, save, rename, go to, delete | the camera's two, "QA porch" saved, renamed "QA gate" (turned to first), gone to `204`, deleted `204` |
| 5 | Home position | set here `200`, return by itself `400`, go home `204` |
| 6 | The camera's own events | `vehicle` (Tapo's `IsVehicle` on `TPSmartEvent`), then `motion` (a line crossed, ended by itself) |
| 7 | A hub restart | online again from what was saved (Media 2 included) |

### The virtual device (5)

Probe 35 ms, both H.264 profiles, a JPEG snapshot, `encoders: h264 1280x720@10, h264 640x360@10 (switch to H.264: false)`.
WS-Discovery names it "Onvif" (its `hardware` scope; "Onvif" isn't a
maker). Through a fresh hub: added in 0.1 s, streaming, a snapshot, PTZ
`409`, and presets, home position and codec `409` (it has none), a 9.0 s
clip from a simulated person, back after a restart, removed.

## Event mapping

A message is read three ways, first match wins (`events.rs`).

| Source | Topic | Item (Data) | Camstead kind |
|---|---|---|---|
| ONVIF Core, most brands | `tns1:RuleEngine/CellMotionDetector/Motion` | `IsMotion` | motion |
| Hikvision, Dahua, Uniview, Axis (Profile T) | `tns1:VideoSource/MotionAlarm` | `State` | motion |
| Hikvision, Dahua IVS, Bosch, i-PRO, Uniview | `tns1:RuleEngine/FieldDetector/ObjectsInside` | `IsInside` (+ `ClassTypes`) | motion, or the class |
| Hikvision, Dahua, i-PRO, Bosch | `tns1:RuleEngine/LineDetector/Crossed` | `ObjectId` (no state) | motion for 5 s, or the class (`ObjectType`) |
| i-PRO, Bosch | `…/LoiteringDetector/ObjectIsLoitering`, `…/MotionRegionDetector/Motion` | `IsLoitering`, `State` | motion |
| Tapo | `…/CellMotionDetector/People`, `…/PeopleDetector/People` | `IsPeople` | person |
| Tapo | `…/TPSmartEventDetector/TPSmartEvent`, `…/CellMotionDetector/TpSmartEvent` | `IsVehicle`, `IsPet`, `IsPeople` | vehicle, pet, person |
| Tapo | `…/CellMotionDetector/LineCross`, `…/Intrusion` | `IsLineCross`, `IsIntrusion` | motion |
| Tapo | `…/CellMotionDetector/Tamper`; parcels | `IsTamper`, `IsPackageDeliver`, `IsPackagePickup` | none |
| Ajax, i-PRO, Axis AOA, Hanwha IVA | `…/ObjectDetection/Object`, `…/ObjectAnalytics/…` | `ClassTypes` = `Human`, `Vehicle`, `Bicycle`, `Animal` | person, vehicle, vehicle, pet (empty: all off) |
| Reolink (ONVIF) | `…/MyRuleDetector/PeopleDetect`, `FaceDetect`, `VehicleDetect`, `DogCatDetect`, `Visitor`, `BabyCry` | `State` | person, person, vehicle, pet, visitor, cry |
| Reolink | `…/MyRuleDetector/Package` | `State` | none |
| Axis | `tns1:RuleEngine/tnsaxis:VMD3/…`, `tnsaxis:CameraApplicationPlatform/VMD/…`, `tns1:Device/tnsaxis:Sensor/PIR`, `tns1:VideoAnalytics/tnsaxis:MotionDetection` | `active`, `state` | motion |
| Hanwha | `tns1:VideoAnalytics/tnssamsung:MotionDetection`, `tnssamsung:IVA/FaceDetection` | `State` | motion, person |
| Any | `UserAlarm/IVA/HumanShapeDetect` | `State` | person |
| Any | `Device/Trigger/DigitalInput`, `tnshik:AlarmIn`, `HardwareFailure/…`, `VideoSource/GlobalSceneChange/…`, `ImageToo…`, `TamperDetector` | | none |

`IsNot…` items are never a kind. Package, tamper, line crossing and
intrusion have no kind of their own in Camstead: the last two are motion
unless the message names a class.

## The app

Camera settings → Controls shows "Video codec / This camera sends H.265"
to the owner of a camera with `codecSwitch`; a tap asks "Switch to H.264?"
("Every phone plays H.264.", Switch / Cancel), then says "Now H.264". It's
what live view's "Set the camera to H.264" (ADR 0049) points to. Pan and
tilt hides the return switch and its time for a home position (no return
by itself).

The frames are the app's goldens (`app/test/goldens/codec_golden_test.dart`,
the fake hub repository; Lagoon, Lagoon Night and Sunrise at 1× and 2×
text), rendered by `flutter test` on Linux, not captured on a device.

| # | Screen | File |
|---|---|---|
| 1 | Camera settings with an H.265 ONVIF camera (the owner) | [01_camera_settings_codec.png](01_camera_settings_codec.png) |
| 2 | Switch to H.264? | [02_switch_to_h264.png](02_switch_to_h264.png) |
| 3 | Pan and tilt: ONVIF presets and a home position | [03_pan_tilt_home_position.png](03_pan_tilt_home_position.png) |

## Not checked

- A real camera of any brand here: Tapo, Hikvision, Dahua, Uniview, Axis,
  Hanwha, i-PRO, Xiongmai. Each mapping comes from documented examples and
  parsers' test cases; a brand's own firmware may name things otherwise.
- A real encoder switch (the fake changes its answers, not a stream);
  whether a camera's stream address changes with its codec.
- Talk through an ONVIF back-channel on a camera with a speaker (the
  virtual device and the fake have none; the code is the Reolink driver's,
  checked on the E1 Pro).
- HTTP Digest on a real Hikvision set to "Digest" only, and how a camera
  treats a request with both Digest and a token.
- Lockouts themselves: the driver sends one refused login per 10 minutes;
  no camera's counter was watched.
