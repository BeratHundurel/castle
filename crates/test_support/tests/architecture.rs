use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct CargoMetadata {
    packages: Vec<CargoPackage>,
    workspace_root: PathBuf,
}

#[derive(Debug, Deserialize)]
struct CargoPackage {
    name: String,
    manifest_path: PathBuf,
    dependencies: Vec<CargoDependency>,
}

#[derive(Debug, Deserialize)]
struct CargoDependency {
    name: String,
    kind: Option<String>,
    optional: bool,
}

static CARGO_METADATA: OnceLock<CargoMetadata> = OnceLock::new();

#[test]
fn workspace_packages_follow_the_allowed_dependency_graph() {
    let metadata = cargo_metadata();
    let workspace_packages = workspace_packages(metadata);
    let allowed_local_dependencies = BTreeMap::from([
        (
            "app",
            set(&[
                "board",
                "command_palette",
                "document_editor",
                "quick_capture",
                "runtime",
                "settings",
                "shell",
                "storage",
            ]),
        ),
        ("runtime", set(&["storage"])),
        ("settings", set(&[])),
        (
            "board",
            set(&[
                "calendar",
                "document_export",
                "runtime",
                "storage",
                "workflow",
                "workspace",
            ]),
        ),
        ("command_palette", set(&["runtime", "settings", "storage"])),
        ("quick_capture", set(&["runtime", "storage"])),
        ("castle-mcp", set(&["storage"])),
        (
            "document_editor",
            set(&[
                "document_export",
                "mermaid_renderer",
                "runtime",
                "settings",
                "storage",
                "text_diff",
                "workspace",
            ]),
        ),
        ("document_export", set(&[])),
        ("entity", set(&[])),
        ("migration", set(&[])),
        ("mermaid_renderer", set(&[])),
        (
            "shell",
            set(&[
                "board",
                "calendar",
                "calendar_ui",
                "workflow",
                "workflow_ui",
                "command_palette",
                "document_editor",
                "document_export",
                "runtime",
                "settings",
                "storage",
                "workspace",
            ]),
        ),
        (
            "storage",
            set(&["calendar", "entity", "migration", "workflow"]),
        ),
        ("calendar", set(&[])),
        ("calendar_ui", set(&["calendar"])),
        ("workflow", set(&[])),
        ("workflow_ui", set(&["mermaid_renderer", "workflow"])),
        ("test_support", set(&[])),
        ("text_diff", set(&[])),
        ("workspace", set(&["runtime", "settings", "storage"])),
    ]);

    assert_eq!(
        workspace_packages.keys().copied().collect::<BTreeSet<_>>(),
        allowed_local_dependencies
            .keys()
            .copied()
            .collect::<BTreeSet<_>>(),
        "the architecture allow-list must cover every workspace package"
    );

    for (package_name, package) in workspace_packages {
        let actual = production_dependencies(package)
            .filter(|dependency| allowed_local_dependencies.contains_key(dependency.name.as_str()))
            .map(|dependency| dependency.name.as_str())
            .collect::<BTreeSet<_>>();
        let expected = allowed_local_dependencies
            .get(package_name)
            .expect("workspace package should have an architecture entry");

        assert_eq!(
            &actual, expected,
            "{package_name} has unexpected local production dependency edges"
        );
    }
}

#[test]
fn persistence_and_protocol_dependencies_stay_in_their_own_layers() {
    let metadata = cargo_metadata();
    let workspace_packages = workspace_packages(metadata);

    for package_name in [
        "app",
        "runtime",
        "settings",
        "board",
        "castle-mcp",
        "command_palette",
        "quick_capture",
        "document_editor",
        "shell",
        "workspace",
    ] {
        assert_excludes_production_dependencies(
            workspace_packages
                .get(package_name)
                .expect("consumer package should exist"),
            &["entity", "migration", "sea-orm"],
        );
    }

    assert_excludes_production_dependencies(
        workspace_packages
            .get("storage")
            .expect("storage package should exist"),
        &["rmcp", "schemars"],
    );
}

#[test]
fn headless_packages_do_not_depend_on_gpui() {
    let metadata = cargo_metadata();
    let workspace_packages = workspace_packages(metadata);

    for package_name in [
        "calendar",
        "castle-mcp",
        "entity",
        "migration",
        "storage",
        "workflow",
    ] {
        assert_excludes_production_dependencies(
            workspace_packages
                .get(package_name)
                .expect("headless package should exist"),
            &["gpui-kit"],
        );
    }
}

fn cargo_metadata() -> &'static CargoMetadata {
    CARGO_METADATA.get_or_init(|| {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("test_support crate should be inside the workspace");
        let output = Command::new(env!("CARGO"))
            .args([
                "metadata",
                "--format-version",
                "1",
                "--no-deps",
                "--manifest-path",
            ])
            .arg(workspace.join("Cargo.toml"))
            .output()
            .expect("cargo metadata should run");

        assert!(
            output.status.success(),
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("cargo metadata should return valid JSON")
    })
}

fn workspace_packages(metadata: &CargoMetadata) -> BTreeMap<&str, &CargoPackage> {
    metadata
        .packages
        .iter()
        .filter(|package| package.manifest_path.starts_with(&metadata.workspace_root))
        .map(|package| (package.name.as_str(), package))
        .collect()
}

fn production_dependencies(package: &CargoPackage) -> impl Iterator<Item = &CargoDependency> {
    package
        .dependencies
        .iter()
        .filter(|dependency| dependency.kind.as_deref() != Some("dev"))
}

fn runtime_dependencies(package: &CargoPackage) -> impl Iterator<Item = &CargoDependency> {
    production_dependencies(package).filter(|dependency| !dependency.optional)
}

fn assert_excludes_production_dependencies(package: &CargoPackage, forbidden: &[&str]) {
    let dependencies = runtime_dependencies(package)
        .map(|dependency| dependency.name.as_str())
        .collect::<BTreeSet<_>>();
    for dependency in forbidden {
        assert!(
            !dependencies.contains(dependency),
            "{} has forbidden production dependency {dependency}",
            package.name
        );
    }
}

fn set<'a>(items: &'a [&'a str]) -> BTreeSet<&'a str> {
    items.iter().copied().collect()
}
