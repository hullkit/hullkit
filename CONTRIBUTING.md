# Contributing to Hullkit

Thanks for helping. Hullkit is at the design and prototype stage; the plan is in [`docs/spec.md`](docs/spec.md).

## Pull requests

1. Create a branch from `main`.
2. Make your change, with tests where it changes behavior, following [`docs/rust-guidelines.md`](docs/rust-guidelines.md).
3. Run the checks below before you push.
4. Open a pull request. Its title must follow the commit format below, because pull requests are squash-merged and the title becomes the commit on `main`.
5. CI checks every commit message in the pull request and the pull request title, and runs the checks in the [CI baseline](docs/rust-guidelines.md#ci-baseline).

### Checks before you push

```bash
cargo fmt --all -- --check
```

```bash
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
```

```bash
cargo test --workspace --locked
```

Changes to the plugin contract (`hullkit-wit`) or the manifest schema need approval from both the host and SDK owners, and must land with matching SDK and conformance updates in the same pull request.

## Commit messages

Commit messages and pull request titles follow [Conventional Commits](https://www.conventionalcommits.org):

```text
<type>(<optional scope>): <description>

<optional body>

<optional footer>
```

| Type | Use it for |
| --- | --- |
| `feat` | A new feature |
| `fix` | A bug fix |
| `docs` | Documentation only |
| `refactor` | A code change that neither fixes a bug nor adds a feature |
| `perf` | A performance improvement |
| `test` | Adding or fixing tests |
| `build` | Build system or dependencies |
| `ci` | CI configuration |
| `chore` | Other changes that don't touch source or tests |
| `style` | Formatting only |
| `revert` | Reverting a previous commit |

- **Scope** is the package name without the `hullkit-` prefix, for example `feat(core): add command routing` or `fix(permissions): reject empty env names`. Use `spec` for `docs/spec.md` and `prototype` for `prototype/`.
- **Description** is lowercase, in the imperative ("add", not "added"), with no final period.
- **Breaking changes** add `!` after the type or scope, for example `feat(wit)!: rename run to run-v2`, and explain the break in a `BREAKING CHANGE:` footer.

### Check a message locally

Node.js is needed only for this check. Install commitlint once:

```bash
npm install --global @commitlint/cli@19 @commitlint/config-conventional@19
```

Then, from the repository root, check your last commit:

```bash
commitlint --from HEAD~1
```

Or check a message before you commit it:

```bash
echo "feat(core): add command routing" | commitlint
```

## Markdown

Write each paragraph and list item on a single line. Don't insert line breaks inside a sentence or paragraph; let editors wrap the text.

## Running the prototype

```bash
rustup target add wasm32-wasip1
```

```bash
cd prototype && ./e2e.sh
```

## License

By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE).
