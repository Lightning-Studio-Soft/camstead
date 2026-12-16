# Organizing cameras, plain-language plans, and Phone only honesty

## Context

The first days of real use (2026-10-13, Phone only, one camera) found:

- Renaming and grouping cameras were buried (Settings → Cameras, and groups
  under sharing). The live view had no settings button.
- App lock wasn't offered at first setup.
- Plans named "relay" without saying what it is. Cloud recording had no
  visible price, and in Phone only it was hidden with no reason.
- In Phone only the app said "hub" (e.g. "5.6 GB free on the hub") to
  someone who has none.

## Decision

1. **One camera page, three ways in.** A camera's settings (name, groups,
   its own settings, cloud recording, remove) open from the live view's
   gear, a long press on its tile, and Settings → Cameras. A long press also
   offers rename, groups and remove directly. Group sections on the cameras
   list have Edit, and New group sits under the list; both reuse the group
   editor (ADR 0009). One `CameraOrganizer` does it all: putting a camera in
   groups updates each group it joins or leaves.
2. **App lock is offered once**, the first time the cameras show after
   setting Camstead up (not in demo mode): a PIN, then Face ID or a
   fingerprint when the phone has one. "Not now" isn't asked again
   (`LocalPrefs.kLockOffered`); Settings → App lock has it.
3. **Phone only says "this phone", and shows what needs a hub instead of
   hiding it.** `phoneOnlyActive()` (the hub is this app's own and not the
   home's always-on hub) picks the wording for errors, the History storage
   card, the offline banner and Settings. Home & Away, Clip storage and Cloud
   recording show, marked "Needs a hub at home", with a sheet that says why
   and how to get a hub (a computer at home; on Android, this phone with Use
   as hub; Pair hub). As the home's hub (Use as hub) the phone keeps them
   hidden as before.
4. **Plans explain themselves.** Each Plus line has an info button. Relay's
   sheet says what it is (away video that can't connect straight to the hub
   goes through our server), what's free (1 GB a month, about 2 hours), and
   that home viewing never uses it. Cloud recording has its own section with
   three typical cameras priced by the plan builder's model
   (`recordingQuote`) at their store tier's localized price: events 7 days,
   24/7 7 days, 24/7 HD 30 days. Set up opens cloud recording, or the
   needs-a-hub sheet in Phone only.

## Consequences

- Copy stays within the rules (buttons ≤ 2 words); sheets scroll at large
  text sizes.
- The examples' prices follow the store's tier products; a store that
  doesn't answer shows the tier in USD.
- Every on-device journey marks the lock offer as shown (`launchApp`'s
  `offerLock`), so it covers none of them.
