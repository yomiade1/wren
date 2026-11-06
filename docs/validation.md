# Validation scope

The Windows production runtime is the C# implementation. Rust and browser prototypes are not part of the release build.

Executed locally on 2026-11-06:

- Compiled the desktop application, CLI, installer, and portable development application from source using Visual Studio 2019 Roslyn and .NET Framework desktop assemblies.
- Six production formatter self-tests.
- Thirty production-boundary regression checks in `tests/RegressionTests.cs`: settings and history round trips, atomic write failure, corruption preservation, storage permission/path errors, retention and deletion, malformed and unsupported audio, safe insertion preconditions, export collision protection, strict CLI parsing, subtitle serialization, and real named-pipe timeout/cancellation/reconnection.
- Packaged installer checks with `--no-integrations`: distinct exact GUI/CLI payload extraction, custom directory, locked upgrade rollback, retry, idempotent upgrade, changed-file preservation, uninstall preserving unrelated files, and the installed uninstaller helper waiting for its launcher before removing itself from the installation directory.
- Packaged CLI storage failure returns exit code 1 without an unhandled .NET exception.

Not established by these checks:

- Microphone hardware, recognition accuracy, and successful real-language transcription.
- Clipboard round trips and focus restoration across actual editors, terminals, password fields and elevated processes.
- Registry, PATH, Start Menu and Desktop integrations in a disposable user profile. File-only installer tests deliberately avoid host configuration changes.
- Isolation against another Windows account or remote client. Explicit pipe ACLs are source-verified; current-user transport is runtime-tested.
- Signed release output: a trusted signing certificate must be supplied by the owner. Development executables are not production releases.
- Rust prototype correctness or parity with C#.

Before distribution, perform an interactive Windows 10/11 smoke test: record from a non-default microphone, verify that the saved WAV and recognized words match; cancel during recognition and review; switch focus during processing; test unavailable UI Automation/password fields; round-trip text/HTML/image/file clipboard contents and copy new content during restoration; export a WAV with leading silence to SRT/VTT; upgrade and uninstall with integrations in a disposable user profile; then validate the signed installer and extracted payload signatures.
