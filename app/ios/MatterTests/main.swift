import Foundation

// The Matter extension's hand-off (ios/Matter, ADR 0102) against
// contracts/fixtures/matter/ (what the app writes and reads) and
// contracts/fixtures/hub/add_camera_request_matter.json (what the hub
// takes). On the Mac: tool/test_matter_extension.sh.

var failures = 0
func check(_ ok: Bool, _ what: String) {
  print(ok ? "ok   \(what)" : "FAIL \(what)")
  if !ok { failures += 1 }
}

func json(_ path: String) -> [String: Any] {
  try! JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: path)))
    as! [String: Any]
}

func data(_ j: Any) -> Data { try! JSONSerialization.data(withJSONObject: j, options: [.sortedKeys]) }

func same(_ a: Data, _ b: Any) -> Bool {
  guard let x = try? JSONSerialization.jsonObject(with: a) else { return false }
  return NSDictionary(dictionary: x as! [String: Any]).isEqual(to: b as! [String: Any])
}

let fixtures = CommandLine.arguments[1]
var targetJson = json("\(fixtures)/matter/ios_target.json")
targetJson["_comment"] = nil
var results = json("\(fixtures)/matter/ios_results.json")
results["_comment"] = nil
let request = json("\(fixtures)/hub/add_camera_request_matter.json")

// Setup codes, as the app's AddCameraCubit.setupCodeText reads them.
check(MatterPayload.setupCode("3497-011-2332") == "34970112332", "the manual code, dashes dropped")
check(MatterPayload.setupCode(" 3497 0112 332 ") == "34970112332", "and spaces")
check(
  MatterPayload.setupCode("7497 0112 3326 5521 3270 4") == "749701123326552132704",
  "the 21-digit form")
check(
  MatterPayload.setupCode("mt:-24J0AFN00KA064IJ3P0") == "MT:-24J0AFN00KA064IJ3P0",
  "a QR code's text")
for bad in ["", "1234", "3497011233", "MT:", "MT:a b", "code", "٣٤٩٧٠١١٢٣٣٢"] {
  check(MatterPayload.setupCode(bad) == nil, "refuses \"\(bad)\"")
}

// Discriminators (the spec's test device: 3840, short 15).
let short = MatterPayload.discriminator("34970112332")
check(short == .short(15), "the manual code's short discriminator")
check(short?.matches(3840) == true && short?.matches(3584) == false, "matches by its top bits")
check(MatterPayload.discriminator("749701123326552132704") == .short(15), "the 21-digit form's")
check(MatterPayload.discriminator("MT:-24J0AFN00KA064IJ3P0") == .long(3840), "a QR code's whole one")
check(MatterPayload.discriminator("MT:Y.K9042C00KA0648G00") == .long(3840), "the spec's QR example")
check(MatterPayload.discriminator("MT:Y.K9") == nil, "a short QR text has none")
check(MatterPayload.discriminator("94970112332") == nil, "a first digit past 7")
check(MatterPayload.matches(txt: ["D": "3840", "CM": "2"], .short(15)), "a commissionable record")
check(!MatterPayload.matches(txt: ["D": "3840", "CM": "0"], .short(15)), "a closed window")
check(!MatterPayload.matches(txt: ["D": "3584"], .long(3840)), "another camera")
check(!MatterPayload.matches(txt: ["CM": "1"], .short(15)), "no D")

// The target the app writes.
let target = MatterTarget.parse(data(targetJson))
check(
  target
    == MatterTarget(
      hubId: "0192a8f0-0000-7000-8000-000000000001", home: "Home",
      urls: [URL(string: "https://192.168.1.76:8443")!, URL(string: "https://100.64.0.7:8443")!],
      pin: "wbPGo4E8MLDE-r_UD47qiKPKm9pyg-zLR1nY_HmbhAs", token: "dGVzdCB0b2tlbiwgbm90IGEgcmVhbCBvbmU",
      phoneOnly: false), "reads the app's target")
var v2 = targetJson
v2["v"] = 2
check(MatterTarget.parse(data(v2)) == nil, "another version")
var plain = targetJson
plain["urls"] = ["http://192.168.1.76:8443", "file:///etc/passwd"]
check(MatterTarget.parse(data(plain)) == nil, "only https addresses")
var noToken = targetJson
noToken["token"] = ""
check(MatterTarget.parse(data(noToken)) == nil, "no token, no target")

// What the extension leaves for the app.
let camera = data((results["added"] as! [String: Any])["camera"]!)
let added = MatterOutcome.added(camera: camera, name: "Front door")
let pending = MatterOutcome.pending(code: "34970112332", name: "Front door")
let failed = MatterOutcome.failed(
  status: 409, code: "camera_offline", message: "no Matter camera with that code answered")
check(same(added.data, results["added"]!), "added, as the fixture")
check(same(pending.data, results["pending"]!), "pending, as the fixture")
check(same(failed.data, results["failed"]!), "failed, as the fixture")
check(same(MatterOutcome.unknown.data, results["unknown"]!), "unknown, as the fixture")
for o in [added, pending, failed, MatterOutcome.unknown] {
  check(MatterOutcome.parse(o.data) == o, "\(o.logLine) reads back")
}
check(added.done && pending.done && !failed.done && !MatterOutcome.unknown.done, "which ones Apple shows as done")
check(
  MatterOutcome.pending(code: "34970112332", name: nil).named(" Front door ") == pending,
  "the sheet's name, trimmed")
check(pending.named("  ") == pending, "an empty name changes nothing")
check(failed.named("x") == failed, "a failure takes no name")
check(!pending.logLine.contains("3497") && !added.logLine.contains("Front"), "log lines carry no code")

// The hand-off to the hub, against a fake.
final class FakeHub: HubTransport, @unchecked Sendable {
  var up: Set<String> = []
  var answer: HubAnswer = .answered(status: 201, body: camera)
  var probes: [String] = []
  var posts: [(url: String, token: String, body: Data)] = []
  func reachable(_ base: URL, pin: String) async -> Bool {
    probes.append(base.absoluteString)
    return pin == target!.pin && up.contains(base.absoluteString)
  }
  func addCamera(_ base: URL, pin: String, token: String, body: Data) async -> HubAnswer {
    posts.append((base.absoluteString, token, body))
    return answer
  }
}

let t = target!
var hub = FakeHub()
hub.up = ["https://100.64.0.7:8443"]
var outcome = await MatterCommission.run(payload: "3497-011-2332", target: t, host: nil, transport: hub)
check(outcome == .added(camera: camera, name: nil), "added at the address that answers")
check(hub.probes == ["https://192.168.1.76:8443", "https://100.64.0.7:8443"], "tried in order")
check(hub.posts.count == 1 && hub.posts[0].url == "https://100.64.0.7:8443", "one add, there")
check(hub.posts.first?.token == t.token, "with the device token")
check(same(hub.posts.first?.body ?? Data(), request), "the hub's own Matter add request")

hub = FakeHub()
hub.up = ["https://192.168.1.76:8443"]
outcome = await MatterCommission.run(
  payload: "34970112332", target: t, host: "192.168.1.81:5540", transport: hub)
var withHost = request
withHost["host"] = "192.168.1.81:5540"
check(same(hub.posts.first?.body ?? Data(), withHost), "the camera's address when the phone found it")

hub = FakeHub()
outcome = await MatterCommission.run(payload: "34970112332", target: t, host: nil, transport: hub)
check(outcome == .pending(code: "34970112332", name: nil), "no address answers: pending")
check(hub.posts.isEmpty, "and nothing sent")

hub = FakeHub()
hub.up = Set(t.urls.map(\.absoluteString))
hub.answer = .answered(
  status: 409,
  body: Data(#"{"error":{"code":"camera_offline","message":"no Matter camera with that code answered"}}"#.utf8))
outcome = await MatterCommission.run(payload: "34970112332", target: t, host: nil, transport: hub)
check(outcome == failed, "the hub's error")
check(hub.posts.count == 1, "not sent to the next address")

hub = FakeHub()
hub.up = Set(t.urls.map(\.absoluteString))
hub.answer = .lost
outcome = await MatterCommission.run(payload: "34970112332", target: t, host: nil, transport: hub)
check(outcome == .unknown && hub.posts.count == 1, "a lost answer is never sent again")

hub = FakeHub()
hub.up = Set(t.urls.map(\.absoluteString))
hub.answer = .unreachable
outcome = await MatterCommission.run(payload: "34970112332", target: t, host: nil, transport: hub)
check(hub.posts.count == 2 && outcome == .pending(code: "34970112332", name: nil),
  "a handshake that fails sends nothing: the next address, then pending")

hub = FakeHub()
hub.up = Set(t.urls.map(\.absoluteString))
hub.answer = .answered(status: 201, body: Data("not json".utf8))
outcome = await MatterCommission.run(payload: "34970112332", target: t, host: nil, transport: hub)
check(outcome == .unknown, "a 201 that isn't a camera")

hub = FakeHub()
hub.up = Set(t.urls.map(\.absoluteString))
outcome = await MatterCommission.run(payload: "MT:no", target: t, host: nil, transport: hub)
check(
  outcome == .failed(status: 400, code: "bad_setup_code", message: "the onboarding payload doesn't read")
    && hub.probes.isEmpty, "a payload that doesn't read goes nowhere")

// The keychain stand-in.
let store = MemoryHandoffStore()
_ = store.write(.target, data(targetJson))
_ = store.write(.result, pending.data)
store.clear()
check(store.items.isEmpty, "clear drops both items")

// The pin, as the app's certificateFingerprint (base64url SHA-256, no padding).
check(
  HubLink.fingerprint(Data("camstead test certificate".utf8)) == t.pin, "the fixture's pin")
check(HubLink.matches(Data("camstead test certificate".utf8), pin: t.pin + "="), "padding ignored")
check(!HubLink.matches(Data("another certificate".utf8), pin: t.pin), "another certificate")
check(HubLink.nothingSent(URLError(.cannotConnectToHost)), "no connection: nothing sent")
check(HubLink.nothingSent(URLError(.cancelled)), "the pin refused: nothing sent")
check(!HubLink.nothingSent(URLError(.timedOut)), "a timeout may have sent it")
check(!HubLink.nothingSent(URLError(.networkConnectionLost)), "a dropped connection may have")

print(failures == 0 ? "all passed" : "\(failures) failed")
exit(failures == 0 ? 0 : 1)
