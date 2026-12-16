# YAMNet (ONNX)

The classifier behind the hub's crying detection (ADR 0117).

- **Model:** YAMNet by Google LLC, version 1
  (`google/yamnet` on Kaggle, formerly `tfhub.dev/google/yamnet/1`; code in
  `tensorflow/models`, `research/audioset/yamnet`). Licence: Apache License
  2.0 (`LICENSE` beside this file, as the export ships it).
- **This file:** the ONNX export published as `audiomagic/yamnet-onnx` on
  Hugging Face (tf2onnx, opset 15, weights unchanged, the log-mel front end
  inside the graph). Downloaded 2026-12-04 from
  `https://huggingface.co/audiomagic/yamnet-onnx/resolve/main/yamnet.onnx`.
- **SHA-256:** `d3835ffbbd4a1bb3e777f0ca217b5007907f5171dd5d17c4236b95b2af8f908e`
  (16,093,355 bytes). `tests/yamnet.rs` checks it.
- **Changes made by Camstead:** none.
- **Input:** `waveform`, f32, mono 16 kHz in [-1, 1]; the hub gives it
  15,600 samples (0.975 s: one 96-frame patch). **Output** `output_0`:
  521 AudioSet class scores. The hub reads two: 19 "Crying, sobbing" and
  20 "Baby cry, infant cry". Class names come from the AudioSet ontology
  by Google LLC, CC BY 4.0.
