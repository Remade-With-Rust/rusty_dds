# Security policy

## Supported versions

| Version | Fixes |
|---|---|
| Latest 1.x release | yes |
| 0.11 | security fixes until 2027-07-01 |
| 0.10 and older | no |

Security fixes go into a new patch release of the latest 1.x version.

## Reporting a vulnerability

Please report it privately: open the repository's **Security** tab and choose
[**Report a vulnerability**](https://github.com/Remade-With-Rust/rusty_dds/security/advisories/new).
Do not open a public issue for it.

Helpful to include:

- the file or the call that triggers it, as small as you can make it;
- the version of `rusty_dds`, the features you use, and the target;
- what happens: a panic, a wrong read, too much memory, or an endless loop.

We confirm the report, keep you informed in the advisory, and name you in it if
you want. When a fix is released we publish the advisory and request a RUSTSEC
entry.

## What counts

`rusty_dds` reads files from people you do not know. For any input bytes, the
functions that read, decode or plan uploads must return `Ok` or `Err`. These are
security bugs:

- memory unsafety of any kind, in any feature combination;
- a panic or an integer overflow reachable from file contents;
- an endless loop, or work far out of proportion to the size of the file and
  of the image its header declares;
- reading past the limit given to `Dds::read_limited` or
  `DdsView::read_into_limited`.

These are not:

- `Dds::read` using as much memory as the stream holds. It has no limit by
  design; use `Dds::read_limited` for untrusted input.
- a decode using the memory its declared width, height and depth require. Check
  the dimensions first if you have a limit.
- a wrong picture from a valid file. That is an ordinary bug; please open an
  issue.

## How we look for them

- Without the `simd` feature the crate has `#![forbid(unsafe_code)]`. With it,
  `unsafe` exists only for CPU vector instructions, and each such function is
  tested against a plain Rust twin.
- `tests/parser_robustness.rs` feeds damaged files to every public entry point
  on each test run. The [`fuzz/`](fuzz/README.md) targets search for more every
  week in CI.
- Miri checks the vector code for misaligned and invalid reads.
- `cargo deny` checks dependencies for known vulnerabilities, licenses and
  sources on every change and once a week.
