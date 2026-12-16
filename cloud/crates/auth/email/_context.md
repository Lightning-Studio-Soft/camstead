A one-time sign-in code email for Camstead, an open-source app for your own
home cameras. Short, clear, friendly. {code} is a 6-digit number.

Files are named after the locale (`en.json`, later `pt-BR.json`, …). To add
a language: add the file, add the tag to `camstead_platform::locale::SUPPORTED`
and to the `i18n_sources!` list in `src/email.rs`; the
`every_locale_has_every_email_string` test checks keys and placeholders.
