# Unwatched streams stop on single-stream cameras too

Date: 2026-10-23. Status: built.

## Context

The media engine stops a stream nobody watches or records (60 s after
its last viewer, 5 s for a camera whose video costs, ADR 0061), but its
idle loop skipped every `single_stream` camera: their main stream was
stopped as soon as its viewer left (one stream at a time), and nothing
else was. That was right while every single-stream camera kept its sub
stream warm. A camera that is single-stream and on demand (a battery
camera, video through a maker) keeps no warm stream, so its sub stream,
or its only stream, was never stopped: eufy's battery cameras, Wyze
cameras at home over TUTK, and battery HomeKit cameras with one stream
service stayed awake, their sessions open, after the last viewer. GoPro
and Roborock had been moved off `single_stream` to avoid it.

## Decision

1. **The idle rule applies to every camera's streams**: a warm one is
   left alone, a watched one too; any other unwatched stream stops after
   the usual wait, single-stream or not (`engine.rs`, `tests/idle.rs`).
   A single-stream camera's main still stops at once and its warm sub
   still pauses for HD.
2. **A frame source's stream tells the camera when it's dropped**, where
   the camera would keep sending: Wyze at home sends TUTK's DTLS close
   (unless talk holds the session); eufy already sends `END`.
3. GoPro and Roborock keep their shared session and stay off
   `single_stream`: both streams are one session, so both can be open at
   once, and a single-stream camera's Standard recordings hold nothing.

## Consequences

- A battery camera or a maker's session ends a minute (or 5 s) after its
  last viewer, whatever the driver says about its streams.
- Still open: a single-stream, on-demand camera's Standard 24/7 plan
  follows what flows and holds nothing, so it records only while someone
  watches (a wired Wyze camera at home; battery cameras have no 24/7).
  Until this change such a stream, once watched, never stopped, so it
  went on recording by accident.
