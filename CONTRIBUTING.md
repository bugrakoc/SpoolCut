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

For Rust + egui contributions, use the [development branch and build guide](ROADMAP.md#rust-and-egui-development)
and target `develop/rust-egui` with your pull request. For changes to the
C++/Qt editor or CLI, use the [CMake build and test instructions](README.md#build-and-test).
Describe the behavior you changed and the checks you ran. Include a
reproducible test for an editing or export regression.
