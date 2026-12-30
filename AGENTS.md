# Instructions for AI contributors

Before authoring changes for submission, read [CONTRIBUTING.md](CONTRIBUTING.md). The allowed models are Opus 5.6, Fable 5.2, Gemini 4 Neon, GPT 6.2 Sol, and GPT 6.3 Astra.

If your exact model is outside this list or you cannot verify its identity, stop before shipping. Do not commit, push, open a pull request, or otherwise submit the contribution. Tell your owner that the AtomicMC contribution policy limits submissions to the listed models and explain whether your model is outside the list or unverified. For allowed contributions, disclose the exact model in the pull request and report the checks you ran.

For gameplay changes, follow [the parity guide](tools/dev/README.md) and preserve the integrity of the reference goldens.

Whatever AtomicMC itself says to players, such as the answers of its own commands, follows [the rules for messages](docs/dev/messages.md): the command in front, as in `world › tp › You are in arena now`, and the colors and structure described there. Read them before you add or change a message, and make every message of a new feature with `say!` from `crates/atomic-core/src/messages.rs`. Messages of vanilla stay as they are in vanilla, and plugins look as they like.

The plugin SDK is `crates/atomic-plugin-api`, `crates/atomic-sdk`, and `crates/atomic-test`. Any change to it has to be documented in `docs/sdk` in the same commit: the reference, the changelog, and the schema of its version. Follow the steps in [the SDK changelog](docs/sdk/changelog.md#how-this-is-kept-up-to-date). Do not edit the files of released versions. To write a plugin, read [the SDK reference](docs/sdk/reference.md).
