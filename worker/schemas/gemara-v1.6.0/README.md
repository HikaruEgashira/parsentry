# Gemara v1.6.0 schemas

The CUE schemas of [Gemara](https://github.com/gemaraproj/gemara) at tag `v1.6.0`
(commit `14a8b1c02e1b7152781c0af7b6bcd07012f9763c`), unmodified, under the Apache License 2.0
(`LICENSE`). Parsentry embeds them and validates input ControlCatalogs (`#ControlCatalog`) and the
EvaluationLog it writes (`#EvaluationLog`) with `cue vet`.

To update: replace the `*.cue` files and `LICENSE` with those of the new tag, rename this directory,
and update `worker/src/gemara.rs` (`VERSION` and the file list).
