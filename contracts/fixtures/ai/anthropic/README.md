# Claude API fixtures (ADR 0116)

Shapes from Anthropic's documentation (the `claude-api` skill's
`curl/examples.md`, the Batch processing and Vision pages, 2026-12-04).
They were written from those shapes, not recorded: no Anthropic key
existed for dev when Cloud AI was built. Re-record them against dev once
`/camstead/dev/anthropic/api_key` exists (`cloud/agent-notes/ai.md`).

- `describe_request.json`: what `prompts::describe_request` sends for one
  4-byte frame; the system prompt is abbreviated (`prompts.rs` holds it).
- `describe_response.json`, `describe_refusal.json`: a description, and a
  decline (`stop_reason: "refusal"`, HTTP 200).
- `chat_tool_use.json`, `chat_answer.json`: Ask's two turns.
- `batch_created.json`, `batch_ended.json`, `batch_results.jsonl`: a
  summary batch (one success, one error, one expiry).
- `count_tokens.json`: `POST /v1/messages/count_tokens`.
