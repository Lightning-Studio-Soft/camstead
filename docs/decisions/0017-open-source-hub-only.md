# Open source: the hub only

Date: 2026-10-09. Status: **superseded (2026-10-12) by ADR 0026**: everything
is open source, in one repository. Items 3 and 4 (camera code lives in the
hub; the app and the cloud stay camera-agnostic) still stand.

## Context

The idea was to open-source only the hub server, not our backend. So all
camera compatibility has to live in the hub. Nothing had been published yet
(2026-10-09).

## Decision

1. **Open source (Apache-2.0, DCO):**
   - the hub (`hub/`): core types, every camera driver, the media engine,
     the store and the binary;
   - the protocols and fixtures (`contracts/`);
   - the driver SDK and external driver protocol (phase 3);
   - **the self-hosted helper** (2026-10-09). That's `camstead-helper`:
     rendezvous, push relay and TURN credentials. It's open with the cloud
     crates it's built from: `domain`, `platform`, `rendezvous` (the core
     and the local server) and `relay`. Without it the open hub would need
     our closed cloud for remote access (rule 1, ADR 0008), and the
     Lifetime promise (ADR 0016) relies on it.
2. **Closed (Lightning Studio LLC, all rights reserved):**
   - Camstead cloud: `auth`, `wiring`, the Lambdas, the SAM template and
     infra, accounts, plans and IAP, relay metering, recording,
     hubless ingest, and the hosted adapters. The `rendezvous` crate's AWS
     adapter (`aws.rs`, `ddb_registry.rs`) moves into a closed crate at
     the split;
   - the phone app.
3. **All camera compatibility lives in the hub crates**, nowhere else:
   - drivers (Reolink HTTP and Baichuan, RTSP, ONVIF, external drivers),
     discovery and the capability model;
   - camera setup (Wi-Fi over Bluetooth or a QR shown to the lens,
     generated passwords, turning on webhooks, email or FTPS);
   - parsing every event format: Baichuan pushes, ONVIF events, webhook
     bodies, alert emails and FTPS file names;
   - per-model quirks and fallbacks (ADR 0005, `FEATURE_PARITY.md`).
4. **The app and the cloud stay camera-agnostic.**
   - The app renders capabilities (research §3, principle 4).
   - **Phone-only mode (ADR 0012) embeds the hub's crates** in the app as a
     native library (Rust through FFI), so drivers are never rewritten in
     Dart. Moving to a hub later keeps the same code and setup.
   - **Hubless cloud alerts** parse webhooks, emails and FTPS uploads with
     the open crates. A brand added to the hub then works for hubless
     alerts too.
5. **Split before the first public push:**
   - a public hub repo: `hub/`, `contracts/`, the helper, the hub docs;
   - a private repo: `app/`, `cloud/`, the plan and QA;
   - the private side depends on the public crates (git or crates.io);
   - only the hub's history goes public (`git filter-repo` on those
     paths), after `tools/privacy_check.sh` over every commit.

## Consequences

- **The licence must stay permissive.** A closed app that links the hub's
  crates rules out AGPL unless every contributor signs a CLA. That settles
  research §10's licence question in favour of Apache-2.0.
- **Contributors land where they matter most:** camera support. Their
  driver works in a hub, on a phone and for cloud alerts.
- **Trust moves to the hub and the protocols:**
  - Pinned keys and signed signaling keep video private even from a
    compromised cloud, and anyone can check that in the open hub.
  - A closed app and cloud would need an outside audit and a security whitepaper.
- **Self-builders** can't build the app. The official app keeps
  UnifiedPush (Android) and "Your own helper". F-Droid is out.
- **Phase 2d grows:** it now builds the hub library for iOS and Android.
- **Now:** `AGENTS.md` and `hub/AGENTS.md` carry the "camera code lives in
  the hub" rule. `NOTICE`, the README and the licence lines change at the
  split (phase 3).
