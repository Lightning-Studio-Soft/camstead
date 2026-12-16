# Bridges: the cameras another server of the owner's already holds

Date: 2026-10-23. Status: built.
Builds on ADR 0017 (camera code in the hub), 0024 (channels), 0052
(brand presets) and 0056 (a console's cameras as channels).

## Context

Many homes already run a server that holds their cameras: Home Assistant,
a Synology NAS's Surveillance Station, Frigate, Blue Iris. Each reaches
brands Camstead can't (Home Assistant reaches every brand it has an
integration for), and each has a documented local API. Adding their
cameras through them widens Camstead's reach without new drivers per
brand, and stays on the home network: the server is the owner's own, so
no maker-cloud exception (rule 2) applies.

## Decision

1. **A bridge is a driver whose device is a server, and whose channels
   are its cameras** (`choose_channel`, `DeviceKind::Hub` for Home
   Assistant, `Nvr` for the recorders), as an NVR's or a UniFi console's
   (ADR 0056). Each is its own crate and brand (ADR 0075–0078), added by
   brand through its catalog preset, never by probing an address.
2. **`camstead-bridge`** holds what they share:
   - the address as typed, and **HTTPS first**: plain HTTP only for a
     server on the home network (private addresses, `.local`, `.lan`,
     `.home.arpa`, names without a dot), each candidate checked without a
     login before the login goes to the one that answered;
   - **TLS**: a certificate the web's roots vouch for (Nabu Casa, Let's
     Encrypt) is checked as a browser does and never pinned; a server's
     own self-signed one is pinned when its camera is added, and only it
     is accepted after that (kept in `extra` as `pin`: `web` or the
     SHA-256);
   - **a refused login is sent once**, then held 30 minutes per server
     and hash of the login, for every camera of that server: Home
     Assistant bans addresses after failed logins when `ip_ban_enabled`
     is on, DSM blocks after ten, Blue Iris and Frigate rate-limit;
   - one server per address and login, **shared by its cameras** (one
     session, one event feed), held while a camera holds it;
   - events as detections: by id (begin, end, merged, ended once), as
     on/off states, or as pulses; at least 5 s each, and an event whose
     end never comes ends by itself.
3. **The login is the camera's password** (a token or a password), so it
   is sealed in Phone only like any camera password (ADR 0044) and never
   logged; the server's own links that carry a session or a login are
   kept in memory only and logged by their origin.
4. **Each bridge also has a fake** of the server (feature `fake`) that
   speaks its documented API, for the crate's tests, the hub's
   `tests/bridges.rs` and the QA scripts (`docs/qa/2026-10-23-bridges`).

## Consequences

- One login per server reaches all of its cameras; cameras that a
  bridge's server reaches only through a maker's cloud (a Ring in Home
  Assistant) reach Camstead through that server, under that server's
  terms.
- The server must be up for its cameras to play: each is a single point
  of failure the owner already has.
- Built against fakes only; the real servers' quirks are in each ADR.
