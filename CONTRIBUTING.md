# Contributing to SpoolCut

A short [compatibility report](docs/TESTING.md#submit-a-compatibility-report)
helps even if every test you ran passed. Use Issues for reproducible bugs
and concrete feature requests. Use Discussions for compatibility results,
questions and early ideas.

For bugs, include the SpoolCut version, the smallest steps that reproduce
it, the expected and observed results, and any relevant footage characteristics.
Use **Help → System Information** if you want to attach the local report.
Describe sources generically and share sample video only if you have
permission to share it. Project JSON files, logs and screenshots can
contain private paths and names.

For Rust + egui contributions, use the [build guide](prototypes/egui/README.md)
and base your feature or fix branch on `main`; target `main` with your pull
request. The C++/Qt 0.6.0 implementation is a historical reference on
[`cpp-qt`](https://github.com/bugrakoc/SpoolCut/tree/cpp-qt), not the active development stack.
Describe the behavior you changed and the checks you ran. Include a
reproducible test for an editing or export regression.
