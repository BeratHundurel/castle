use super::*;

pub(super) struct ServerLaunch {
    pub executable: PathBuf,
    pub arguments: Vec<String>,
}

pub(super) fn installed_launch() -> Result<ServerLaunch> {
    let executable = installed_server_path()?;
    #[cfg(debug_assertions)]
    {
        let paths = crate::app_paths::AppPaths::discover()?;
        development_launch(executable, &paths.database_path()?)
    }
    #[cfg(not(debug_assertions))]
    {
        Ok(ServerLaunch {
            executable,
            arguments: Vec::new(),
        })
    }
}

#[cfg(any(debug_assertions, test))]
fn development_launch(executable: PathBuf, database: &Path) -> Result<ServerLaunch> {
    let database = std::path::absolute(database)
        .context("failed to resolve Castle's development database path")?;
    Ok(ServerLaunch {
        executable,
        arguments: vec!["--database".into(), database.to_string_lossy().into_owned()],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn development_launch_pins_the_app_database_without_opening_it() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let database = directory.path().join("my workspace").join("castle.db");
        let server = development_launch(PathBuf::from("castle-mcp"), &database)?;
        assert_eq!(
            server.arguments,
            vec![
                "--database".to_string(),
                database.to_string_lossy().into_owned()
            ]
        );
        assert!(!database.exists());
        Ok(())
    }

    #[test]
    fn relative_database_is_independent_of_the_clients_working_directory() -> Result<()> {
        let server = development_launch(PathBuf::from("castle-mcp"), Path::new("castle.db"))?;
        assert_eq!(
            PathBuf::from(&server.arguments[1]),
            env::current_dir()?.join("castle.db")
        );
        assert!(Path::new(&server.arguments[1]).is_absolute());
        Ok(())
    }
}
