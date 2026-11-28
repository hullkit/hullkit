//! Rendered help compared with the committed files in `tests/golden`. Run with
//! `HULLKIT_UPDATE_HELP=1` to rewrite them after an intended change, then review the diff.

use hullkit_help::{Cli, DefaultRenderer, Index, Options, Renderer, to_json};
use hullkit_manifest::Manifest;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn manifests() -> Result<(Manifest, Manifest), Box<dyn std::error::Error>> {
    Ok((
        hullkit_manifest::parse_json(include_str!("fixtures/deploy.json"))?,
        hullkit_manifest::parse_json(include_str!("fixtures/hello.json"))?,
    ))
}

const SPACE: Cli<'static> = Cli {
    bin: "acme",
    version: Some("2.1.0"),
    description: Some("The Acme command line."),
    topic_separator: " ",
};

const COLON: Cli<'static> = Cli {
    topic_separator: ":",
    ..SPACE
};

fn golden(name: &str, actual: &str) -> TestResult {
    let path = format!("{}/tests/golden/{name}", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("HULLKIT_UPDATE_HELP").is_some() {
        std::fs::write(&path, actual)?;
    }
    let expected = std::fs::read_to_string(&path)?;
    assert_eq!(
        actual, expected,
        "{name} differs; rerun with HULLKIT_UPDATE_HELP=1 to update"
    );
    Ok(())
}

fn render(
    cli: &Cli<'_>,
    id: &str,
    options: &Options,
) -> Result<String, Box<dyn std::error::Error>> {
    let (deploy, hello) = manifests()?;
    let mut index = Index::new();
    index.add_plugin(&hello, false);
    index.add_plugin(&deploy, true);
    DefaultRenderer
        .render(cli, &index, id, options)
        .ok_or_else(|| format!("no help for `{id}`").into())
}

#[test]
fn golden_files() -> TestResult {
    let options = Options::default();
    for (name, cli, id) in [
        ("root.txt", SPACE, ""),
        ("topic-deploy-env.txt", SPACE, "deploy:env"),
        ("topic-deploy-env-colon.txt", COLON, "deploy:env"),
        ("command-deploy.txt", SPACE, "deploy"),
        ("command-status.txt", SPACE, "deploy:status"),
        ("command-legacy.txt", SPACE, "deploy:legacy"),
        ("command-env-set.txt", SPACE, "deploy:env:set"),
    ] {
        golden(name, &render(&cli, id, &options)?)?;
    }
    golden(
        "command-deploy-narrow.txt",
        &render(
            &SPACE,
            "deploy",
            &Options {
                width: 10,
                color: false,
            },
        )?,
    )?;
    Ok(())
}

#[test]
fn aliases_and_unknown_ids() -> TestResult {
    let options = Options::default();
    assert_eq!(
        render(&SPACE, "ship", &options)?,
        render(&SPACE, "deploy", &options)?
    );
    let (deploy, hello) = manifests()?;
    let mut index = Index::new();
    index.add_plugin(&hello, false);
    index.add_plugin(&deploy, false);
    assert_eq!(
        DefaultRenderer.render(&SPACE, &index, "nope", &options),
        None
    );
    assert_eq!(
        DefaultRenderer.render(&SPACE, &index, "deploy:nope", &options),
        None
    );
    assert!(index.is_topic("deploy:env"));
    assert!(!index.is_topic("hello"));
    Ok(())
}

#[test]
fn hidden_commands_and_flags_stay_out_of_help() -> TestResult {
    let options = Options::default();
    let root = render(&SPACE, "", &options)?;
    let topic = render(&SPACE, "deploy", &options)?;
    let command = render(&SPACE, "deploy", &options)?;
    for text in [&root, &topic, &command] {
        assert!(!text.contains("internal"), "{text}");
        assert!(!text.contains("debug-trace"), "{text}");
    }
    // A hidden command is still documented when asked for by id.
    assert!(render(&SPACE, "deploy:internal", &options)?.starts_with("Internal\n"));
    Ok(())
}

#[test]
fn color_only_emphasizes_headings() -> TestResult {
    let plain = render(&SPACE, "deploy", &Options::default())?;
    let colored = render(
        &SPACE,
        "deploy",
        &Options {
            color: true,
            ..Options::default()
        },
    )?;
    assert!(colored.contains("\x1b[1mUSAGE\x1b[0m\n"));
    assert_eq!(colored.replace("\x1b[1m", "").replace("\x1b[0m", ""), plain);
    Ok(())
}

#[test]
fn json_for_tooling() -> TestResult {
    let (deploy, hello) = manifests()?;
    let mut index = Index::new();
    index.add_plugin(&hello, false);
    index.add_plugin(&deploy, true);
    let json = to_json(&SPACE, &index);
    golden(
        "help.json",
        &format!("{}\n", serde_json::to_string_pretty(&json)?),
    )?;
    Ok(())
}
