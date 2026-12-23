use super::launch::ServerLaunch;
use super::*;
use jsonc_parser::{ParseOptions, cst::CstRootNode, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SetupOutcome {
    Added,
    Preserved,
}

#[derive(Clone)]
struct OpenCodeConfig {
    loaded_paths: Vec<PathBuf>,
    default_destination: PathBuf,
    custom_destination: Option<PathBuf>,
}

pub(super) fn register_detected_clients() -> Result<String> {
    register_detected_clients_with(|name| env::var_os(name), launch::installed_launch)
}

fn register_detected_clients_with(
    get_env: impl Fn(&str) -> Option<OsString> + Copy,
    server: impl FnOnce() -> Result<ServerLaunch>,
) -> Result<String> {
    let codex_home = codex_home_from(get_env);
    let opencode_paths = opencode_config_paths(get_env);
    let codex_installed = codex_home
        .as_ref()
        .is_ok_and(|home| home.join(CODEX_CONFIG_FILE_NAME).is_file())
        || command_on_path("codex", get_env);
    let opencode_installed = opencode_paths
        .as_ref()
        .is_ok_and(|config| config.loaded_paths.iter().any(|path| path.is_file()))
        || command_on_path("opencode", get_env)
        || ["OPENCODE_CONFIG_CONTENT", "OPENCODE_CONFIG_DIR"]
            .iter()
            .any(|name| get_env(name).is_some_and(|value| !value.is_empty()));
    if !codex_installed && !opencode_installed {
        bail!("No Codex or OpenCode installation was found. Install a client and run setup again.");
    }
    let server = server()?;
    setup_clients_resolved(
        codex_installed.then_some(codex_home),
        opencode_installed.then_some(opencode_paths),
        &server,
    )
}

fn setup_clients_resolved(
    codex_home: Option<Result<PathBuf>>,
    opencode_paths: Option<Result<OpenCodeConfig>>,
    server: &ServerLaunch,
) -> Result<String> {
    let mut completed = Vec::new();
    let mut failures = Vec::new();
    if let Some(home) = codex_home {
        let result = (|| {
            let home = home?;
            let existing = is_registered(&home)?;
            register(&home, &server.executable, &server.arguments)?;
            Ok(if existing {
                SetupOutcome::Preserved
            } else {
                SetupOutcome::Added
            })
        })();
        record_result("Codex", result, &mut completed, &mut failures);
    }
    if let Some(paths) = opencode_paths {
        record_result(
            "OpenCode",
            paths
                .and_then(|paths| register_opencode(&paths, &server.executable, &server.arguments)),
            &mut completed,
            &mut failures,
        );
    }
    if completed.is_empty() && failures.is_empty() {
        bail!("No Codex or OpenCode installation was found.");
    }
    let completed = completed.join(". ");
    if !failures.is_empty() {
        bail!(
            "{}{}{}",
            completed,
            if completed.is_empty() { "" } else { ". " },
            failures.join(". ")
        );
    }
    Ok(format!(
        "{completed}. Restart clients to load changes; project configuration may override global setup."
    ))
}

fn record_result(
    client: &str,
    result: Result<SetupOutcome>,
    completed: &mut Vec<String>,
    failures: &mut Vec<String>,
) {
    match result {
        Ok(SetupOutcome::Added) => {
            completed.push(format!("Added Castle MCP to {client} ({MCP_SERVER_NAME})"))
        }
        Ok(SetupOutcome::Preserved) => completed.push(format!(
            "Preserved {client}'s existing Castle MCP configuration ({MCP_SERVER_NAME})"
        )),
        Err(error) => failures.push(format!("{client}: {error:#}")),
    }
}

fn opencode_config_paths(get_env: impl Fn(&str) -> Option<OsString>) -> Result<OpenCodeConfig> {
    if get_env("OPENCODE_CONFIG_CONTENT").is_some_and(|value| !value.is_empty()) {
        bail!(
            "OpenCode uses OPENCODE_CONFIG_CONTENT. Update that inline configuration to add Castle MCP."
        );
    }
    if get_env("OPENCODE_CONFIG_DIR").is_some_and(|value| !value.is_empty()) {
        bail!("OpenCode uses OPENCODE_CONFIG_DIR. Configure Castle MCP in that custom directory.");
    }
    let config_home = get_env("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            get_env(home_environment_variable())
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        });
    let custom = get_env("OPENCODE_CONFIG")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    if config_home.is_none() {
        return custom
            .map(|path| OpenCodeConfig {
                loaded_paths: vec![path.clone()],
                default_destination: path.clone(),
                custom_destination: Some(path),
            })
            .context("the OpenCode configuration directory is unavailable");
    }
    let config_home = config_home.context("the OpenCode configuration directory is unavailable")?;
    let directory = config_home.join("opencode");
    let mut paths = ["config.json", "opencode.json", "opencode.jsonc"]
        .map(|name| directory.join(name))
        .to_vec();
    if let Some(custom) = &custom {
        paths.push(custom.clone());
    }
    Ok(OpenCodeConfig {
        loaded_paths: paths,
        default_destination: directory.join("opencode.json"),
        custom_destination: custom,
    })
}

fn register_opencode(
    config: &OpenCodeConfig,
    server_path: &Path,
    arguments: &[String],
) -> Result<SetupOutcome> {
    let mut destination = config.default_destination.clone();
    let mut documents = Vec::new();
    let mut has_castle = false;
    for path in &config.loaded_paths {
        let contents = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("failed to read {}", path.display()));
            }
        };
        let document = CstRootNode::parse(&contents, &ParseOptions::default())
            .with_context(|| format!("failed to parse {}", path.display()))?;
        let root = document
            .object_value()
            .with_context(|| format!("{} must contain a JSON object", path.display()))?;
        if let Some(mcp) = root.get("mcp") {
            let servers = mcp.object_value().with_context(|| {
                format!(
                    "OpenCode configuration key `mcp` in {} is not an object",
                    path.display()
                )
            })?;
            if servers.get(MCP_SERVER_NAME).is_some() {
                has_castle = true;
            }
        }
        destination = path.clone();
        documents.push((path.clone(), document));
    }
    if has_castle {
        return Ok(SetupOutcome::Preserved);
    }
    // A custom config is loaded after global files, including when it is new.
    if let Some(custom) = &config.custom_destination {
        destination = custom.clone();
    }
    let document = documents
        .into_iter()
        .find(|(path, _)| *path == destination)
        .map(|(_, document)| document)
        .unwrap_or(CstRootNode::parse("{}\n", &ParseOptions::default())?);
    let root = document
        .object_value()
        .context("OpenCode configuration must contain an object")?;
    let servers = root
        .object_value_or_create("mcp")
        .context("OpenCode configuration key `mcp` is not an object")?;
    let command = std::iter::once(server_path.to_string_lossy().into_owned())
        .chain(arguments.iter().cloned())
        .collect::<Vec<_>>();
    servers.append(
        MCP_SERVER_NAME,
        json!({
            "type": "local",
            "command": (command),
            "enabled": true
        }),
    );
    let parent = destination
        .parent()
        .context("OpenCode configuration directory is unavailable")?;
    fs::create_dir_all(parent).with_context(|| format!("failed to create {}", parent.display()))?;
    write_config_atomically(&destination, &document.to_string())?;
    Ok(SetupOutcome::Added)
}

fn command_on_path(command: &str, get_env: impl Fn(&str) -> Option<OsString>) -> bool {
    let Some(path) = get_env("PATH") else {
        return false;
    };
    let extensions = vec![OsString::new()];
    #[cfg(target_os = "windows")]
    let extensions = extensions
        .into_iter()
        .chain(
            get_env("PATHEXT")
                .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into())
                .to_string_lossy()
                .split(';')
                .map(OsString::from),
        )
        .collect::<Vec<_>>();
    env::split_paths(&path)
        .filter(|directory| !directory.as_os_str().is_empty())
        .any(|directory| {
            extensions.iter().any(|extension| {
                let mut name = OsString::from(command);
                name.push(extension);
                directory.join(name).is_file()
            })
        })
}

pub(super) fn write_config_atomically(destination: &Path, contents: &str) -> Result<()> {
    use std::io::Write as _;
    let parent = destination
        .parent()
        .context("configuration directory is unavailable")?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("failed to prepare {}", destination.display()))?;
    if let Ok(metadata) = fs::metadata(destination) {
        temporary
            .as_file()
            .set_permissions(metadata.permissions())?;
    }
    temporary.write_all(contents.as_bytes())?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(destination)
        .with_context(|| format!("failed to update {}", destination.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_clients(
        codex_home: Option<&Path>,
        opencode_paths: Option<&OpenCodeConfig>,
        server_path: &Path,
    ) -> Result<String> {
        setup_clients_resolved(
            codex_home.map(|path| Ok(path.to_owned())),
            opencode_paths.map(|paths| Ok(paths.clone())),
            &ServerLaunch {
                executable: server_path.to_owned(),
                arguments: Vec::new(),
            },
        )
    }

    fn config_paths(directory: &Path) -> OpenCodeConfig {
        OpenCodeConfig {
            loaded_paths: ["config.json", "opencode.json", "opencode.jsonc"]
                .map(|name| directory.join(name))
                .to_vec(),
            default_destination: directory.join("opencode.json"),
            custom_destination: None,
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn development_setup_pins_database_in_both_clients_and_preserves_the_isolated_server()
    -> Result<()> {
        let directory = tempfile::tempdir()?;
        let codex = directory.path().join("codex");
        fs::create_dir(&codex)?;
        let codex_path = codex.join(CODEX_CONFIG_FILE_NAME);
        let isolated = "[mcp_servers.castle]\ncommand = \"safe-launcher\"\nargs = [\"--database\", \"isolated.db\"]\n";
        fs::write(&codex_path, isolated)?;
        let paths = config_paths(directory.path());
        fs::write(
            &paths.loaded_paths[1],
            r#"{"mcp":{"castle":{"type":"local","command":["safe-launcher"],"enabled":false}}}"#,
        )?;
        let database = directory
            .path()
            .join("my development data")
            .join("castle.db");
        let server = ServerLaunch {
            executable: directory.path().join("castle-mcp.exe"),
            arguments: vec!["--database".into(), database.to_string_lossy().into_owned()],
        };
        setup_clients_resolved(Some(Ok(codex.clone())), Some(Ok(paths.clone())), &server)?;
        let document = fs::read_to_string(&codex_path)?.parse::<DocumentMut>()?;
        assert_eq!(
            document["mcp_servers"]["castle"]["command"].as_str(),
            Some("safe-launcher")
        );
        let args = document["mcp_servers"]["castle-development"]["args"]
            .as_array()
            .expect("development arguments")
            .iter()
            .map(|value| value.as_str().expect("argument string"))
            .collect::<Vec<_>>();
        assert_eq!(
            args,
            vec!["--database", database.to_str().expect("fixture path")]
        );
        let document: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&paths.loaded_paths[1])?)?;
        assert_eq!(document["mcp"]["castle"]["enabled"], false);
        assert_eq!(
            document["mcp"]["castle"]["command"],
            serde_json::json!(["safe-launcher"])
        );
        assert_eq!(
            document["mcp"]["castle-development"]["command"],
            serde_json::json!([
                server.executable.to_string_lossy(),
                "--database",
                database.to_string_lossy()
            ])
        );
        assert!(
            !database.exists(),
            "setup must not open or create workspace data"
        );
        unregister_from(&codex)?;
        assert_eq!(fs::read_to_string(&codex_path)?, isolated);
        Ok(())
    }

    #[test]
    fn sets_up_both_clients_preserving_jsonc_comments_and_other_servers() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let codex = directory.path().join("codex");
        let paths = config_paths(directory.path());
        let original = "{\n  // keep my settings\n  \"model\": \"custom/model\",\n  \"mcp\": {\"docs\": {\"type\": \"remote\", \"url\": \"https://example.com/mcp\"}},\n}\n";
        fs::write(&paths.loaded_paths[2], original)?;
        let server = Path::new(r"C:\Program Files\Castle\Castle-MCP.exe");
        let message = setup_clients(Some(&codex), Some(&paths), server)?;
        assert!(message.contains("Added Castle MCP to Codex"));
        assert!(message.contains("Added Castle MCP to OpenCode"));
        let output = fs::read_to_string(&paths.loaded_paths[2])?;
        assert!(output.contains("// keep my settings"));
        let root = CstRootNode::parse(&output, &ParseOptions::default())?;
        let object = root.object_value().expect("configuration object");
        assert_eq!(
            object
                .get("model")
                .expect("model")
                .value()
                .expect("model value")
                .to_string(),
            "\"custom/model\""
        );
        let mcp = object.object_value("mcp").expect("MCP map");
        assert!(mcp.get("docs").is_some());
        let castle = mcp.object_value(MCP_SERVER_NAME).expect("Castle MCP");
        assert_eq!(
            castle
                .get("type")
                .expect("type")
                .value()
                .expect("type value")
                .to_string(),
            "\"local\""
        );
        assert_eq!(
            castle
                .get("enabled")
                .expect("enabled")
                .value()
                .expect("enabled value")
                .to_string(),
            "true"
        );
        let command = castle
            .get("command")
            .expect("command")
            .value()
            .expect("command value")
            .to_string();
        assert_eq!(
            serde_json::from_str::<Vec<String>>(&command)?,
            vec![server.to_string_lossy()]
        );
        let before = fs::read_to_string(&paths.loaded_paths[2])?;
        let second = setup_clients(Some(&codex), Some(&paths), Path::new("replacement-server"))?;
        assert!(second.contains("Preserved Codex"));
        assert!(second.contains("Preserved OpenCode"));
        assert_eq!(fs::read_to_string(&paths.loaded_paths[2])?, before);
        assert!(!paths.loaded_paths[1].exists());
        Ok(())
    }

    #[test]
    fn preserves_existing_disabled_or_custom_servers_in_all_global_files() -> Result<()> {
        for file_index in 0..3 {
            let directory = tempfile::tempdir()?;
            let paths = config_paths(directory.path());
            let original = serde_json::json!({"mcp": {(MCP_SERVER_NAME): {"type": "local", "command": ["custom"], "enabled": false}}}).to_string();
            fs::write(&paths.loaded_paths[file_index], &original)?;
            assert_eq!(
                register_opencode(&paths, Path::new("castle-mcp"), &[])?,
                SetupOutcome::Preserved
            );
            assert_eq!(
                fs::read_to_string(&paths.loaded_paths[file_index])?,
                original
            );
            for (index, path) in paths.loaded_paths.iter().enumerate() {
                assert_eq!(path.exists(), index == file_index);
            }
        }
        Ok(())
    }

    #[test]
    fn malformed_opencode_settings_are_never_overwritten() -> Result<()> {
        for original in ["{broken", "[]", "{\"mcp\":false}", "{\"mcp\":null}"] {
            let directory = tempfile::tempdir()?;
            let paths = config_paths(directory.path());
            fs::write(&paths.loaded_paths[1], original)?;
            assert!(register_opencode(&paths, Path::new("castle-mcp"), &[]).is_err());
            assert_eq!(fs::read_to_string(&paths.loaded_paths[1])?, original);
            assert!(!paths.loaded_paths[2].exists());
        }
        Ok(())
    }

    #[test]
    fn partial_failure_reports_the_client_that_was_registered() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let codex = directory.path().join("codex");
        let paths = config_paths(directory.path());
        fs::write(&paths.loaded_paths[2], "{broken")?;
        let error = setup_clients(Some(&codex), Some(&paths), Path::new("castle-mcp"))
            .expect_err("invalid OpenCode config");
        assert!(error.to_string().contains("Added Castle MCP to Codex"));
        assert!(error.to_string().contains("OpenCode:"));
        assert!(is_registered(&codex)?);
        Ok(())
    }

    #[test]
    fn uses_xdg_and_custom_opencode_config_paths() -> Result<()> {
        let paths = opencode_config_paths(|name| match name {
            "USERPROFILE" | "HOME" => Some("user-home".into()),
            "XDG_CONFIG_HOME" => Some("custom-config-home".into()),
            "OPENCODE_CONFIG" => Some("overrides/custom.jsonc".into()),
            _ => None,
        })?;
        assert_eq!(
            paths.loaded_paths[2],
            PathBuf::from("custom-config-home/opencode/opencode.jsonc")
        );
        assert_eq!(
            paths.loaded_paths[3],
            PathBuf::from("overrides/custom.jsonc")
        );
        Ok(())
    }

    #[test]
    fn custom_config_is_created_instead_of_writing_a_lower_priority_global_file() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut paths = config_paths(directory.path());
        fs::write(&paths.loaded_paths[1], "{\"model\":\"keep\"}")?;
        let custom = directory.path().join("custom.jsonc");
        paths.loaded_paths.push(custom.clone());
        paths.custom_destination = Some(custom);
        register_opencode(&paths, Path::new("castle-mcp"), &[])?;
        assert_eq!(
            fs::read_to_string(&paths.loaded_paths[1])?,
            "{\"model\":\"keep\"}"
        );
        assert!(fs::read_to_string(&paths.loaded_paths[3])?.contains("castle-mcp"));
        Ok(())
    }

    #[test]
    fn detects_cli_without_running_it_or_creating_client_configs() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let executable = directory
            .path()
            .join(format!("opencode{}", env::consts::EXE_SUFFIX));
        fs::write(executable, [])?;
        assert!(command_on_path("opencode", |name| (name == "PATH")
            .then(|| directory.path().as_os_str().to_owned())));
        assert!(!command_on_path("codex", |name| (name == "PATH")
            .then(|| directory.path().as_os_str().to_owned())));
        assert!(setup_clients(None, None, Path::new("castle-mcp")).is_err());
        Ok(())
    }

    #[test]
    fn validates_later_configs_before_preserving_an_existing_server() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let paths = config_paths(directory.path());
        let original =
            serde_json::json!({"mcp": {(MCP_SERVER_NAME): {"enabled": false}}}).to_string();
        fs::write(&paths.loaded_paths[0], &original)?;
        fs::write(&paths.loaded_paths[2], "{broken")?;
        assert!(register_opencode(&paths, Path::new("castle-mcp"), &[]).is_err());
        assert_eq!(fs::read_to_string(&paths.loaded_paths[0])?, original);
        assert_eq!(fs::read_to_string(&paths.loaded_paths[2])?, "{broken");
        Ok(())
    }

    #[test]
    fn opencode_override_errors_do_not_block_codex_setup() -> Result<()> {
        for variable in ["OPENCODE_CONFIG_CONTENT", "OPENCODE_CONFIG_DIR"] {
            let directory = tempfile::tempdir()?;
            let codex = directory.path().join("codex");
            fs::create_dir_all(&codex)?;
            fs::write(codex.join(CODEX_CONFIG_FILE_NAME), "model = \"keep\"\n")?;
            let error = register_detected_clients_with(
                |name| {
                    if name == "CODEX_HOME" {
                        Some(codex.as_os_str().to_owned())
                    } else if name == variable {
                        Some("custom-inline-or-directory".into())
                    } else {
                        None
                    }
                },
                || {
                    Ok(ServerLaunch {
                        executable: PathBuf::from("castle-mcp"),
                        arguments: Vec::new(),
                    })
                },
            )
            .expect_err("unsupported override is reported");
            assert!(is_registered(&codex)?);
            assert!(error.to_string().contains("Added Castle MCP to Codex"));
            assert!(error.to_string().contains(variable));
        }
        Ok(())
    }

    #[test]
    fn opencode_setup_uses_xdg_or_custom_config_without_a_home_environment() -> Result<()> {
        for use_custom in [false, true] {
            let directory = tempfile::tempdir()?;
            let xdg = directory.path().join("xdg");
            let custom = directory.path().join("custom.jsonc");
            let config = if use_custom {
                custom.clone()
            } else {
                xdg.join("opencode/opencode.json")
            };
            fs::create_dir_all(config.parent().expect("config parent"))?;
            fs::write(&config, "{\"model\":\"keep\"}")?;
            let message = register_detected_clients_with(
                |name| match name {
                    "OPENCODE_CONFIG" if use_custom => Some(custom.as_os_str().to_owned()),
                    "XDG_CONFIG_HOME" if !use_custom => Some(xdg.as_os_str().to_owned()),
                    _ => None,
                },
                || {
                    Ok(ServerLaunch {
                        executable: PathBuf::from("castle-mcp"),
                        arguments: Vec::new(),
                    })
                },
            )?;
            assert!(message.contains("Added Castle MCP to OpenCode"));
            assert!(!message.contains("Codex"));
            assert!(fs::read_to_string(&config)?.contains("castle-mcp"));
        }
        Ok(())
    }

    #[test]
    fn absent_clients_do_not_resolve_the_server_or_create_files() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let result = register_detected_clients_with(
            |name| {
                (name == home_environment_variable())
                    .then(|| directory.path().as_os_str().to_owned())
            },
            || panic!("server resolution must follow client discovery"),
        );
        assert!(
            result
                .expect_err("no installed clients")
                .to_string()
                .contains("No Codex or OpenCode")
        );
        assert_eq!(fs::read_dir(directory.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn new_opencode_config_uses_json_and_atomic_replacement_preserves_original_on_failure()
    -> Result<()> {
        let directory = tempfile::tempdir()?;
        let paths = config_paths(directory.path());
        register_opencode(&paths, Path::new("castle-mcp"), &[])?;
        assert!(paths.loaded_paths[1].is_file());
        assert!(!paths.loaded_paths[2].exists());
        let original = fs::read_to_string(&paths.loaded_paths[1])?;
        let blocked = directory.path().join("blocked");
        fs::create_dir(&blocked)?;
        fs::write(blocked.join("keep"), "original")?;
        assert!(write_config_atomically(&blocked, "replacement").is_err());
        assert_eq!(fs::read_to_string(blocked.join("keep"))?, "original");
        assert_eq!(fs::read_to_string(&paths.loaded_paths[1])?, original);
        write_config_atomically(&paths.loaded_paths[1], "{\"replacement\":true}")?;
        assert_eq!(
            fs::read_to_string(&paths.loaded_paths[1])?,
            "{\"replacement\":true}"
        );
        assert_eq!(
            fs::read_dir(directory.path())?.count(),
            2,
            "temporary files must be removed"
        );
        Ok(())
    }
}
