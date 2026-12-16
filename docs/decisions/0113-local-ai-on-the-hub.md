# Free local AI on the hub: detection, smart search and captions

Date: 2026-12-04. Status: accepted and built. Cloud AI (ADR 0116) is a
separate, opt-in paid feature; this one is free, runs on the hub and needs no
account.

## Context

Most cameras say only "motion"; the ones that tell people from cars and
pets do it on the camera, often badly, and some makers charge for it.
Competitors sell AI hubs (Camect) or give it away on their own box (Eufy).
Camstead's hub already has every camera's video, decodes H.264 keyframes
into pictures (ADR 0106) and keeps a picture of each event; what's missing
is something that looks at those pictures. Rule 1 (local first) and rule 2
(cameras never leave the LAN) mean it has to run on the hub, on whatever
the hub is: a computer, a Raspberry Pi, or the phone app's built-in hub.

## Decision

1. **One runtime, pure Rust: tract** (`tract-onnx`, pinned to 0.23.11, the
   version ADR 0117's sound detection uses). ONNX models on the CPU, one
   thread a model, no C++ library to cross-compile for Android armv7 and
   arm64, iOS, Windows and the Pi. The code is the `camstead-ai` crate; the
   hub's wiring is `camstead-hub::ai`.
2. **Three tasks, permissive models only, pinned by URL, size and SHA-256**
   (`camstead_ai::catalog`):

   | Task | Model | Licence | Download | Cost measured (one thread) |
   |---|---|---|---|---|
   | Detection: people, vehicles, animals with boxes | YOLOX-Nano (phone, small) / YOLOX-Tiny (computer), COCO | Apache-2.0 | 3.7 / 20 MB | 30 / 85 ms a picture |
   | Smart search: picture and text embeddings | CLIP ViT-B/32, 8-bit | MIT | 155 MB | 300 ms a picture, 50 ms a query |
   | Captions: one line about the picture | ViT-GPT2, 8-bit | Apache-2.0 | 245 MB | 3.5 s a picture |

   Measured on the dev workstation under load (`camstead-ai`'s
   `ai_probe` example); a Pi is several times slower, so the tier (3)
   decides. No face recognition and no parcels in v1: no permissive model
   the hub can run finds parcels, and faces need their own decision
   (consent, biometric law).
3. **Tiers, from the machine** (`camstead_ai::tier`): *off* under 1.5 GB of
   memory; *phone* (the hub in the app) detection on event pictures only;
   *small* (under 4 cores or 6 GB, small ARM boards) detection, sampling
   every 2 s; *desktop* everything, sampling every 1 s. The AI page shows
   the tier and why, and offers only what the tier allows.
4. **Off until the owner turns it on, per task.** Turning a task on
   downloads its model once into `<data>/models/<id>/`, each file as
   `.part`, checked by size and SHA-256 before it gets its name; a file
   that fails is deleted. After that, everything works offline (rule 1).
   Turning a task off deletes its model. A self-hosted hub can point at its
   own mirror (`CAMSTEAD_AI_MIRROR`, files at `<mirror>/<id>/<file>`).
   Nothing about the pictures ever leaves the hub.
5. **What the hub looks at:**
   - **Event pictures:** every event's picture is analysed once: boxes and
     labels, its embedding for search, then its caption (lowest priority).
   - **Samples while a camera is busy:** while any of its detections is
     active, the hub decodes the newest keyframe of the video it already
     receives (no extra request to the camera, ADR 0106) at most once per
     tier interval and runs detection on it. The phone tier doesn't sample.
6. **Backpressure, never a backlog.** One worker thread runs all models.
   Samples are latest-wins per camera (an unprocessed sample is replaced
   by a newer one); event pictures wait in a queue of 64, captions in
   another of 64, oldest dropped when full. Order: samples, event pictures,
   then captions. The AI page shows what waits, what was dropped and the
   last run's time.
7. **Detections become event kinds.** A person seen makes `person`
   active, a car, bus, truck, motorcycle or bicycle `vehicle`, a cat or
   dog `pet` (other COCO animals, a cow or a horse, name nothing: amended
   2026-12-05 after a dog was called a cow), alongside what the camera says (the union): a camera that only
   says "motion" gets person, vehicle and pet events. A kind the hub saw
   stays active 10 s after it was last seen, so events don't flicker
   between samples. Its boxes use ADR 0112's `Position`; with the hub's
   motion zones on, a kind it saw counts only while one of its boxes counts
   in the zone and outside the privacy zones (`MotionZone::counts`, as for
   any source's boxes).
8. **The event carries what was found:** `Event.ai` = `labels` (the most
   specific words, "dog", "truck"), `boxes` (`Position`), `caption`, and
   `byHub` when the hub, not the camera, raised it. Alert text uses the
   label ("Dog at Back yard"); the History shows the caption.
9. **Search** (`GET /v1/events/search?q=`): with the search model, events
   ranked by how well their picture matches the words; without it, by
   their labels and captions. Results respect a device's camera scope.

## Consequences

- A hub on a laptop or mini PC gives every camera people, vehicle and pet
  alerts for free, plus "find the red car" search and one-line captions.
- Models are 3.7 MB to 425 MB; the AI page says how big before the owner
  agrees, and a download needs the internet once.
- Detection on a sample costs one core at most a few percent of the time
  on a computer; on a Pi the tier keeps it to detection.
- `camstead-ai` adds tract to every hub build, including the phone
  library; a phone build that can't afford it gets the *phone* tier.

## Rejected

- **ONNX Runtime** (faster, GPU): a C++ library per platform and ABI,
  heavier phone builds; revisit for GPUs on computers.
- **Frigate as the AI:** already a source (`camstead-frigate`); the hub's
  own AI is for people without one.
- **Analysing every frame:** the cost grows with cameras and the gain over
  keyframes while busy is small.

## Later

Faces (needs its own ADR), parcels, GPU on computers, larger detectors on
strong machines.

## Changes

- 2026-12-05: per-camera switches (`GET/PUT /v1/cameras/{id}/ai`, on by
  default; the camera settings' "Hub AI" row), and each switch of the
  hub's tasks or a camera's is an `aiSwitched` line in the activity log.
- 2026-12-13: **what the hub's AI may raise** (changes 7). A doorbell that
  reports people itself kept alerting for a person when only cars passed. The
  doorbell was right; the hub's own detection boxed a fixed thing
  at the edge of the picture as a person, with a middling score, each time
  a car woke the sampler.
  - *A kind the camera reports itself is raised only by the camera* (its
    driver's `capabilities.detections`). The hub's AI still labels those
    events. A camera that only says "motion" gets person, vehicle and pet
    from the hub as before.
  - *Scenery never counts* (`camstead_core::scenery`, one per camera, in
    memory, samples and event pictures alike): a place the model is never
    sure of (under 70) seen 3 times over 5 minutes; a vehicle that stands
    for 60 s; anything that stays 6 hours without leaving. It raises
    nothing and is left out of labels, boxes and alert words. Someone seen
    surely (70 or more) in a learned place still counts.
  - *Raising needs a score of 60*; a label needs only the model's own
    threshold.
  - Cost: after a restart the hub learns again, so on a camera that only
    says "motion" an unsure fixed thing that reaches 60 can raise a few
    events in the first minutes; a person the model never scores 60 raises
    none there (the camera's motion event is kept).
