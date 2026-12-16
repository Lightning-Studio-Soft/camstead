# Test pictures for the local AI (ADR 0113)

Public-domain photos of public places from Wikimedia Commons, released CC0,
scaled down to keep the repository small. No homes and no cameras of ours
(AGENTS.md rule 11).

| File | Wikimedia Commons original | What the models should find |
|---|---|---|
| `person.jpg` | "Man walking down Rue Coquerez, Lille, 2026.jpg" | a person |
| `truck.jpg` | "1938 Dodge Pickup (modified).jpg" | a truck or car |
| `dogs.jpg` | "Dog owner walking his dogs on the beach..JPG" | dogs and a person |

`yolox_classes.json` isn't a picture: YOLOX output rows written by hand for
`tests/detect_classes.rs` (which COCO classes name things; no model needed).
