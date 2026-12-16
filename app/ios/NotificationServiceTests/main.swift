import Foundation

// The extension's decryption against contracts/fixtures/push/event.json (the
// vector Rust and Dart also check) and the app's share (ios_share.json).
// On the Mac: tool/test_push_extension.sh.

var failures = 0
func check(_ ok: Bool, _ what: String) {
  print(ok ? "ok   \(what)" : "FAIL \(what)")
  if !ok { failures += 1 }
}

let path = CommandLine.arguments[1]
let fixture = try! JSONSerialization.jsonObject(
  with: Data(contentsOf: URL(fileURLWithPath: path))) as! [String: Any]
let seed = PushAlert.base64url(fixture["deviceSeed"] as! String)!
let hubId = fixture["hubId"] as! String
let ciphertext = fixture["ciphertext"] as! String
let startedAt = PushAlert.date("2026-10-04T20:15:12.829Z")!
let other = "0192a8f0-0000-7000-8000-000000000002"

let alert = PushAlert.open(
  ciphertext: ciphertext, seed: seed, hubIds: [other, hubId],
  now: startedAt.addingTimeInterval(60))
check(
  alert
    == PushAlert(
      hubId: hubId, cameraId: "0192a8f0-0000-7000-8000-0000000000c1", kind: "person",
      cameraName: "Test camera"), "decrypts the fixture (second hub)")
check(
  PushAlert.open(ciphertext: ciphertext, seed: seed, hubIds: [other], now: startedAt) == nil,
  "an unpaired hub can't read it")
check(
  PushAlert.open(
    ciphertext: ciphertext, seed: seed, hubIds: [hubId],
    now: startedAt.addingTimeInterval(16 * 60)) == nil, "older than 15 minutes is dropped")
check(
  PushAlert.open(
    ciphertext: ciphertext, seed: seed, hubIds: [hubId],
    now: startedAt.addingTimeInterval(-16 * 60)) == nil, "15 minutes ahead is dropped")
var tampered = Array(ciphertext)
tampered[60] = tampered[60] == "A" ? "B" : "A"
check(
  PushAlert.open(ciphertext: String(tampered), seed: seed, hubIds: [hubId], now: startedAt)
    == nil, "a changed byte is refused")
var wrongSeed = seed
wrongSeed[1] ^= 1  // (byte 0's low bits are cleared by X25519)
check(
  PushAlert.open(ciphertext: ciphertext, seed: wrongSeed, hubIds: [hubId], now: startedAt) == nil,
  "another phone's key can't read it")
check(
  PushAlert.open(ciphertext: "AAAA", seed: seed, hubIds: [hubId], now: startedAt) == nil,
  "too short")
check(
  PushAlert.open(
    ciphertext: String(repeating: "A", count: 8193), seed: seed, hubIds: [hubId],
    now: startedAt) == nil, "too long")
check(
  PushAlert.date("2026-10-04T20:15:12.829123456Z") == PushAlert.date("2026-10-04T20:15:12Z"),
  "nanoseconds parse")
check(PushAlert.date("2026-10-04T22:15:12+02:00") == startedAt,
  "offsets parse")

// What the app writes (contracts/fixtures/push/ios_share.json).
let share = PushShare.parse(try! Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[2])))
check(share?.seed == seed && share?.hubIds == [hubId], "reads the app's share")
check(
  share.flatMap { s in alert.flatMap(s.title) } == "Test camera saw someone",
  "titles as a sentence with the camera")
check(share.flatMap { s in alert.map(s.body) } == "", "the title names the camera")
check(
  share?.title(
    for: PushAlert(hubId: hubId, cameraId: "c", kind: "unknown", cameraName: "Nursery"))
    == "Nursery saw movement",
  "an unknown kind is movement")
let older = PushShare(seed: seed, hubIds: [hubId], labels: share?.labels ?? [:])
check(alert.flatMap(older.title) == "Person", "an older share: the word")
check(alert.map(older.body) == "Test camera", "and the camera under it")
check(PushShare.parse(Data(#"{"v":1,"seed":"AAAA","hubIds":[]}"#.utf8)) == nil, "short seed")

// Captions (contracts/push.md, ADR 0116): Cloud AI's, else the hub's.
func plain(_ extra: String, ai: String = "") -> Data {
  Data(
    (#"{"v":1,"hubId":"\#(hubId)","kind":"event","cameraName":"Front Door","#
      + #""event":{"cameraId":"c","kind":"person","startedAt":"2026-10-04T20:15:12Z"\#(ai)}"#
      + extra + "}").utf8)
}
let captioned = PushAlert.parse(
  plain(#","caption":"  A person walks up to the door. ""#), hubId: hubId, now: startedAt)
check(captioned?.caption == "A person walks up to the door.", "reads Cloud AI's caption")
check(
  share.flatMap { s in captioned.map(s.body) } == "A person walks up to the door.",
  "the caption is the alert's text")
check(
  share.flatMap { s in captioned.flatMap(s.title) } == "Front Door saw someone",
  "under the sentence")
check(captioned.map(older.body) == "Front Door", "an older share keeps the camera")
var hidden = share
hidden?.hidePictures = true
check(
  hidden.flatMap { s in captioned.map(s.body) } == "",
  "pictures hidden: no caption on the lock screen")
check(
  hidden.flatMap { s in captioned.flatMap(s.title) } == "Front Door saw someone",
  "only the sentence")
let hubWords = PushAlert.parse(
  plain("", ai: #","ai":{"caption":"A man with a parcel."}"#), hubId: hubId, now: startedAt)
check(hubWords?.caption == "A man with a parcel.", "else the hub's own caption")
check(
  PushAlert.parse(
    plain(#","caption":"A cloud caption.""#, ai: #","ai":{"caption":"The hub's."}"#),
    hubId: hubId, now: startedAt)?.caption == "A cloud caption.", "Cloud AI's first")
check(
  PushAlert.parse(plain(#","caption":"   ""#), hubId: hubId, now: startedAt)?.caption == nil,
  "a blank caption is none")
check(
  PushAlert.parse(
    plain(#","caption":""# + "\"" + String(repeating: "a", count: 501) + "\""), hubId: hubId,
    now: startedAt)?.caption == nil, "an overlong caption is none")
check(
  PushAlert.parse(plain(#","caption":7"#), hubId: hubId, now: startedAt)?.caption == nil,
  "only a string")
check(alert?.caption == nil, "the fixture has none")
check(PushShare.parse(Data(#"{"v":2}"#.utf8)) == nil, "another version")

// Alert pictures (contracts/fixtures/push/picture.json, also opened by Rust
// and Dart).
let pf = try! JSONSerialization.jsonObject(
  with: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[3]))) as! [String: Any]
let picture = PushPicture(json: pf["picture"])
let sealedPicture = PushAlert.base64url(pf["sealed"] as! String)!
check(picture != nil, "reads a picture's id and key")
check(
  picture?.open(sealedPicture) == PushAlert.base64url(pf["plain"] as! String),
  "opens the sealed picture")
check(
  picture?.open(answer: Data("{\"picture\":\"\(pf["sealed"] as! String)\"}".utf8))
    == PushAlert.base64url(pf["plain"] as! String), "opens a helper's answer")
var flipped = sealedPicture
flipped[20] ^= 1
check(picture?.open(flipped) == nil, "a changed byte is refused")
let moved = PushPicture(json: ["id": "AAAAAAAAAAAAAAAAAAAAAA", "key": (pf["picture"] as! [String: Any])["key"]!])
check(moved != nil && moved?.open(sealedPicture) == nil, "the id is bound in")
check(PushPicture(json: ["id": "short", "key": "x"]) == nil, "a bad id or key is no picture")
check(
  picture?.url(at: "https://api.mycamstead.com/")?.absoluteString
    == "https://api.mycamstead.com/v1/relay/pictures/\(picture!.id)", "the helper's address")
check(picture?.url(at: "file:///etc/passwd") == nil, "only http(s) helpers")
check(share?.helpers[hubId] == "https://api.mycamstead.com", "the share names each hub's helper")
check(share?.hidePictures == false, "and whether pictures stay off the lock screen")
check(
  PushShare.parse(Data(#"{"v":1,"seed":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8","hubIds":[]}"#.utf8))?
    .hidePictures == true, "an older share hides pictures")

// Doorbell rings (contracts/fixtures/push/ring.json, also read by Rust and
// Dart; ADR 0023).
let rf = try! JSONSerialization.jsonObject(
  with: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[4]))) as! [String: Any]
let rung = PushAlert.date("2026-10-12T18:04:31.250Z")!
let ring = PushAlert.open(
  ciphertext: rf["ciphertext"] as! String, seed: seed, hubIds: [hubId], now: rung)
check(ring?.ring == PushRing(quiet: false) && ring?.kind == "visitor", "reads a ring")
check(ring?.cameraName == "Front Door", "the ring's camera")
let hushed = PushAlert.open(
  ciphertext: (rf["quiet"] as! [String: Any])["ciphertext"] as! String, seed: seed,
  hubIds: [hubId], now: rung)
check(hushed?.ring == PushRing(quiet: true), "a ring in quiet hours")
check(alert?.ring == nil, "an ordinary alert is no ring")
check(share.flatMap { s in ring.flatMap(s.title) } == "Someone rang Front Door", "a ring's title")
check(PushRing(json: "yes") == nil && PushRing(json: [String: Any]()) == PushRing(quiet: false),
  "only an object is a ring")
check(PushPicture.ringWaits.reduce(0, +) <= 3, "a ring waits little for its picture")

// The ring's sound this phone picked (ADR 0119): a name in the app's
// Library/Sounds, never a path.
check(share?.ringSound == "camstead-ring-0a1b2c3d.caf", "the share names the ring's sound")
check(older.ringSound == nil, "an older share rings with iOS's default")
for bad in [
  "../camstead-ring-0a1b2c3d.caf", "/var/camstead-ring-0a1b2c3d.caf", "camstead-ring-0A1B2C3D.caf",
  "camstead-ring-0a1b2c3.caf", "camstead-ring-0a1b2c3d.mp3", "ring.caf", "",
] {
  let json = #"{"v":1,"seed":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8","hubIds":[],"ringSound":"\#(bad)"}"#
  check(PushShare.parse(Data(json.utf8))?.ringSound == nil, "refuses the sound name '\(bad)'")
}

// An alert's buttons: no snooze where the hub is inside this phone.
check(alert.map { share!.category(for: $0) } == "camstead.event", "an alert has both buttons")
var here = share!
here.noSnooze = [hubId]
check(alert.map(here.category) == "camstead.event.settings", "no snooze on the phone's own hub")
check(
  PushShare.parse(
    Data(#"{"v":1,"seed":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8","hubIds":[],"noSnooze":["a"]}"#.utf8))?
    .noSnooze == ["a"], "reads the hubs without a snooze")

print(failures == 0 ? "all passed" : "\(failures) failed")
exit(failures == 0 ? 0 : 1)
