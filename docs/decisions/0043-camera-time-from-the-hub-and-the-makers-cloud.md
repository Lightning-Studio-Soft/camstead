# Camera time from the hub, and the maker's cloud connection as a switch

Date: 2026-10-17. Status: accepted (built 2026-10-17;
`contracts/hub-api.md` → "Camera time from the hub", "Advanced network").
Changes ADR 0041 §1 ("P2P is shown, never changed") and §4.

## Context

The test E1 Pro was on UTC-8 after its reset, not the hub's zone, so its
Sunday 02:00 maintenance restart came at another hour. Its recordings, its
picture's clock and its schedules all use that zone. A camera's time zone is
something nobody should have to set: the hub already has one (Home & Away's
`timeZone`; in Phone only, the phone's).

Reolink cameras take a zone as a standard offset (seconds *west*) and one
summer time rule: the `week`th weekday of a month at a local time, start
and end, as POSIX zones put it. Some zones don't fit: summer time of 30
minutes (Lord Howe; Reolink takes whole hours), offsets past the camera's
range (Kiritimati, UTC+14), a camera without summer time settings, years
whose changes aren't one rule (Morocco's Ramadan pause, then its return to
+00 for good on 2026-09-20).

Reolink's P2P (UID) keeps an outbound connection to Reolink's servers so
Reolink's own app reaches the camera from anywhere. Camstead never uses it
(rule 2), and ADR 0041 only showed it. This lets a camera's owner turn it off.

## Decision

1. **The hub keeps every camera's zone, summer time and clock in step with
   its own zone, on by default** (one switch per hub). It checks a camera
   when it comes online (added, or back after being offline), when its zone
   changes or the switch goes on, and daily: it reads, compares, and writes
   only what differs. The clock is set from the hub's when it's more than
   30 s off; a hub whose own clock says before 2026 leaves clocks alone.
2. **The zone becomes this year's rule, checked against the zone itself.**
   jiff's database gives the year's transitions; the rule is checked with
   the camera's own reading of it at every change of either, from now to
   the year's end. What doesn't fit gets the zone's offset *now* with
   summer time off, and the hub writes again at the zone's next change
   (`nearest`, logged). A zone that never changes again is exact. The
   daily check picks up next year's rule on 1 January.
3. **A zone write sets the clock in the zone the camera had** (Reolink reads
   it so, ADR 0041); if the camera still reads more than 30 s off, the hub
   sets the clock once more in the new zone. Never a loop.
4. **A fresh hub doesn't know its zone** (Home & Away's default `UTC`, never
   chosen): it keeps only the clocks right. The app sends its owner's phone
   zone (and, for the hub inside the app, the phone's on every start).
   While a camera follows the hub, its zone isn't edited by hand
   (`409 follows_hub`); switch it off first.
5. **The maker's cloud connection is the owner's switch, either way, off
   recommended.** Offered in "Secure this camera" too, unticked until the
   owner ticks it (2026-10-18: optional, never forced). Camstead still never
   uses it: Phone only's remote viewing through the UID (ADR 0012) was
   never built (ADR 0018), so nothing in Camstead needs it on.

## Consequences

- Cameras' recordings, pictures and maintenance follow the home's zone
  without anyone touching them; the test E1 Pro restarts at 02:00
  local time.
- `nearest` cameras are an hour off for at most the seconds between the
  zone's change and the hub's write; one checked while offline at that
  moment is put right when it comes back.
- Only Reolink cameras on their own are kept in step. ONVIF cameras
  (`SetSystemDateAndTime` with a POSIX zone) and NVR channels (the
  recorder's clock) are left for later.
- With P2P off, Reolink's own app reaches the camera only at home; the hub
  is unaffected (checked on the E1 Pro).
