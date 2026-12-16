# Security policy

Camstead watches people's homes, so we take reports seriously.

## Reporting a vulnerability

Please **don't open a public issue**. Email **support@mycamstead.com**, or, if
this repository's **Security** tab offers **Report a vulnerability**, use that
(GitHub's private reporting). Tell us:

- what's affected: the hub, the app, Camstead cloud or the self-hosted
  helper, and the version or commit;
- how to reproduce it, and what an attacker gains;
- whether you'd like to be credited.

We answer within a few days, agree on a fix and a date with you, and credit
you in the release notes if you want.

## What's in scope

- The hub's API, pairing and pinned certificate, device tokens and roles.
- Remote access: the rendezvous, signed signaling, TURN credentials.
- Push: the end-to-end encryption of alerts and alert pictures.
- The app: pairing, App lock, storing credentials, decrypting pushes.
- Camstead cloud: accounts and sign-in, plans and purchases, the relay.

Camera firmware bugs belong to the camera's maker; tell us too if Camstead
makes one easier to reach. Please never test against cameras, hubs or
accounts that aren't yours.
