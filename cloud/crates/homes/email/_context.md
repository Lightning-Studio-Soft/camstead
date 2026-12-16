Short emails from Camstead, an open-source app for your own home cameras.
Two are about a camera an account holds (contracts/homes.md §3):

- `takenOver.*`: someone factory-reset the camera and added it to their
  own home, so it left the reader's home.
- `join.*`: someone asked to see the camera; the reader approves or denies
  in the app.

One the reader asked for in the app (contracts/homes.md §8):

- `hubSetup.*`: how to set up the Camstead hub on a computer at home, with
  the setup page's link (`{link}`) and four short steps. It goes only to
  the account's own address.

{camera} is the reader's own name for the camera ("Front Door"). Never add
serial numbers, hashes or anything secret. Files are named after the
locale; to add one, add the file, the tag to
`camstead_platform::locale::SUPPORTED` and to `i18n_sources!` in
`src/mail.rs`.
