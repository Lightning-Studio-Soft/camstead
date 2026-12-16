# Camera administration, and following a camera to a new address

Date: 2026-10-17. Status: accepted (built 2026-10-17;
`contracts/hub-api.md` → "Camera administration", "Advanced network").

**Changed by ADR 0043 (2026-10-17):** P2P is the owner's switch (off
recommended), and the hub keeps cameras' zones in step with its own.

## Context

Reolink parity asks for the camera's users and passwords, its time,
firmware, restart and reset, and its network: address, DNS, ports and
services. Two of these can cut the hub off from its own camera. A new
password the hub doesn't keep, or one it keeps that the camera didn't take,
locks the hub out. A new address moves the camera where the hub isn't
looking, and under DHCP nobody knows the address in advance. A factory-reset
camera also signs in as `admin` with no password: anyone at home can.

## Decision

1. **Owners change, admins read.** Every write is the owner's. The hub's
   own login is never deleted, nor the last admin, and its password changes
   only through "Secure this camera". Services the hub needs (Reolink:
   HTTPS, RTSP, Baichuan) stay on, on their port. UPnP can only go off and
   P2P is shown, never changed: rule 2.
2. **The hub sets a strong password, all or nothing.** It makes 24 letters
   and digits from its injected randomness. It writes them to the store as
   *pending* beside the old one, sets them on the camera, logs in afresh
   (never a session already open), and checks the serial. Only then are
   they the camera's password, and the driver starts again with them. On a
   refusal or a failed login it puts the old one back. When the answer is
   lost, it keeps whichever password logs in. When neither does, it keeps
   both and tries again until one works, after a restart too. Nobody sees
   the password; a camera whose hub is gone is reset. The app offers it
   when a camera is added with its factory login.
3. **A new address is a move the hub follows.** Before writing, the hub
   checks the new address:
   - it's on one of the hub's own networks (`not_hub_network` otherwise);
   - it isn't the hub's own address or another camera's, and nothing
     answers there (a TCP connect or refusal on 80, 443, 554, 9000 or 22;
     `address_in_use`);
   - for DHCP, the camera is on the hub's /24 and its MAC or serial is
     known (`cant_follow`).

   The driver writes services first and the address last, and a lost
   answer counts as "maybe moved". The hub then looks for the camera:
   - at the new fixed address, every 5 s;
   - else (DHCP, or after 30 s) at the addresses its neighbour table
     (`/proc/net/arp`) has for the MAC, then where the brand's discovery
     finds one, then where it was.

   At each it logs in afresh with the camera's login and checks the serial.
   Any other device is tried once, so a wrong guess costs it one failed
   login, far under Reolink's lockout of 10. Only a camera found changes
   what the hub stores: its host, and its driver started again there.
   After 3 minutes it's `lost` and stays where the hub knew it; `POST
   …/locate` looks again (also for a camera the router moved by itself).
4. **Clocks from the hub.** A time write always sets the camera's clock from
   the hub's. Reolink reads the clock's fields in the zone it had before the
   write, so the driver sends the hub's time in that zone. IANA zones become
   the camera's month, week, weekday and hour rule (jiff). A factory reset
   removes the camera from the hub with its history, as Remove does.

## Consequences

- No step can leave the hub without a password that works, or pointing at
  an address it never checked. A move on a network the hub can't see is
  refused rather than attempted.
- The neighbour table is Linux's: the hub inside an Android app (no
  `/proc/net/arp` since Android 10) finds a moved camera by discovery and
  serial only, more slowly.
- Firmware checks go through Reolink's servers (the camera's own
  `CheckFirmware`), only when the owner asks, and the app says so.
  Firmware files and factory resets were tested against fakes only.
