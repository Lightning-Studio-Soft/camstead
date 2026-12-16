# Legal lines: two helper lines above the button they name

Date: 2026-12-16. Status: **accepted**. An exception to AGENTS.md rule 4's
"helper text ≤ 1 line", for legal lines only.

## Context

- The new terms ask for clickwrap: a line directly above the button the
  person taps, naming that button, with the terms one tap away
  (contracts/accounts.md "Accepting the terms").
- The terms are agreed to; the privacy policy is only read. One line saying
  both would read as agreeing to the privacy policy, which isn't what the
  terms say.

## Decision

1. A legal line may be two short lines, and only these two:
   "By tapping {button}, you agree to the Terms of Service." and "How we use
   your data: Privacy Policy." (`TermsLine`, `terms_en.arb`).
2. They are in body colour, never greyed, and sit directly above the button
   they name (sign-in, "Before you start", "We've updated our terms").
3. Every other helper keeps the one-line rule.

## Consequences

- The sign-in screens, the first-run step and the update sheet carry two
  lines of legal copy; goldens show them at 1x and 2x text in three themes.
- A third legal line, or this exception used for other copy, needs its own
  ADR.
