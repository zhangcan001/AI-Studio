use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

// These are the existing application SQLx exceptions outside DEV-087A. New
// application files must use a port; DEV-087B will handle the two production
// write-side services explicitly.
const EXISTING_APPLICATION_SQLX_ALLOWLIST: &[&str] = &[
    "asset_video_prompt_service.rs",
    "cancellation_e2e.rs",
    "dev036_compatibility.rs",
    "episode_production_service.rs",
    "generation_catalog_service.rs",
    "production_structure_service.rs",
    "project_backup_service.rs",
    "project_template_service.rs",
    "prompt_library_service.rs",
    "shot_batch_service.rs",
    "shot_bulk_service.rs",
    "task_recovery_service.rs",
    "workflow_onboarding_service.rs",
];

const READ_SIDE_APPLICATION_SERVICES: &[&str] = &[
    "production_audit_service.rs",
    "project_command_center_service.rs",
    "project_manifest_service.rs",
    "diagnostics_service.rs",
];

fn visit_rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(directory).expect("application source directory should be readable");
    for entry in entries {
        let path = entry
            .expect("application source entry should be readable")
            .path();
        if path.is_dir() {
            visit_rust_files(&path, files);
        } else if path.extension().and_then(|value| value.to_str()) == Some("rs") {
            files.push(path);
        }
    }
}

fn explicitly_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attribute| {
        attribute.path().is_ident("cfg")
            && attribute
                .parse_args::<syn::Ident>()
                .is_ok_and(|condition| condition == "test")
    })
}

fn item_attrs(item: &syn::Item) -> &[syn::Attribute] {
    use syn::Item::*;
    match item {
        Const(i) => &i.attrs,
        Enum(i) => &i.attrs,
        ExternCrate(i) => &i.attrs,
        Fn(i) => &i.attrs,
        ForeignMod(i) => &i.attrs,
        Impl(i) => &i.attrs,
        Macro(i) => &i.attrs,
        Mod(i) => &i.attrs,
        Static(i) => &i.attrs,
        Struct(i) => &i.attrs,
        Trait(i) => &i.attrs,
        TraitAlias(i) => &i.attrs,
        Type(i) => &i.attrs,
        Union(i) => &i.attrs,
        Use(i) => &i.attrs,
        _ => &[],
    }
}

fn contains_direct_sqlx(source: &str) -> bool {
    use syn::visit::{self, Visit};
    #[derive(Default)]
    struct Sqlx(bool);
    impl<'ast> Visit<'ast> for Sqlx {
        fn visit_item(&mut self, item: &'ast syn::Item) {
            if !explicitly_test(item_attrs(item)) {
                visit::visit_item(self, item);
            }
        }
        fn visit_ident(&mut self, ident: &'ast syn::Ident) {
            self.0 |= matches!(
                ident.to_string().as_str(),
                "sqlx" | "SqlitePool" | "SqliteConnection" | "Transaction" | "FromRow"
            );
        }
    }
    let file = syn::parse_file(source).expect("Rust source must parse");
    let mut scanner = Sqlx::default();
    scanner.visit_file(&file);
    scanner.0
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TestModule {
    path: String,
    declared_in: String,
    declaration: String,
}

fn external_module_path(module: &syn::ItemMod) -> Option<String> {
    module.attrs.iter().find_map(|attribute| {
        if attribute.path().is_ident("path") {
            let syn::Meta::NameValue(value) = &attribute.meta else {
                return None;
            };
            if let syn::Expr::Lit(expr) = &value.value {
                if let syn::Lit::Str(path) = &expr.lit {
                    return Some(path.value());
                }
            }
        }
        None
    })
}

fn valid_test_module(declaration: &str, parent: &str) -> bool {
    let Ok(expected) = syn::parse_str::<syn::ItemMod>(declaration) else {
        return false;
    };
    let Ok(parent) = syn::parse_file(parent) else {
        return false;
    };
    let mut candidates = parent.items.iter().filter_map(|item| match item {
        syn::Item::Mod(m) if m.ident == expected.ident => Some(m),
        _ => None,
    });
    candidates.next().is_some_and(|found| {
        found.content.is_none()
            && explicitly_test(&found.attrs)
            && external_module_path(found) == external_module_path(&expected)
    }) && candidates.next().is_none()
}

fn test_only_files(root: &Path) -> HashSet<String> {
    let manifest: Vec<TestModule> =
        serde_json::from_str(include_str!("../../scripts/test-only-rust-modules.json"))
            .expect("shared test module manifest must parse");
    manifest
        .into_iter()
        .filter_map(|entry| {
            let relative = entry.path.strip_prefix("src-tauri/src/application/")?;
            let parent = fs::read_to_string(root.join(&entry.declared_in))
                .expect("test-module parent must exist");
            assert!(root.join(&entry.path).is_file(), "{}", entry.path);
            assert!(
                valid_test_module(&entry.declaration, &parent),
                "test module is not guarded by its declared parent: {}",
                entry.path
            );
            Some(relative.to_owned())
        })
        .collect()
}

#[test]
fn boundary_guards_follow_test_declarations_without_skipping_later_production() {
    assert!(!contains_direct_sqlx(
        "#[cfg(test)] mod tests { use sqlx::SqlitePool; } fn ordinary() {}"
    ));
    assert!(contains_direct_sqlx(
        "#[cfg(test)] mod tests { use sqlx::SqlitePool; } fn escaped() { sqlx::query(\"SELECT 1\"); }"
    ));
    assert!(contains_direct_sqlx("mod tests { use sqlx::SqlitePool; }"));
    assert!(valid_test_module(
        "#[cfg(test)] mod tests;",
        "#[cfg(test)] mod tests;"
    ));
    assert!(!valid_test_module(
        "#[cfg(test)] mod tests;",
        "// #[cfg(test)] mod tests;\nmod tests;"
    ));
    assert!(!valid_test_module("#[cfg(test)] mod tests;", "mod tests;"));
}

#[test]
fn application_read_side_has_no_sqlx_and_no_unlisted_sqlx_files() {
    let application_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/application");
    let mut files = Vec::new();
    visit_rust_files(&application_root, &mut files);

    let allowlist = EXISTING_APPLICATION_SQLX_ALLOWLIST
        .iter()
        .copied()
        .collect::<HashSet<_>>();
    let read_side = READ_SIDE_APPLICATION_SERVICES
        .iter()
        .copied()
        .collect::<HashSet<_>>();
    let mut unexpected = Vec::new();
    let excluded = test_only_files(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap());

    for path in files {
        let relative = path
            .strip_prefix(&application_root)
            .expect("application file should be below application root")
            .to_string_lossy()
            .replace('\\', "/");
        let file_name = path
            .file_name()
            .and_then(|value| value.to_str())
            .expect("Rust source should have a file name");
        let source = fs::read_to_string(&path).expect("application source should be readable");
        if excluded.contains(&relative) {
            continue;
        }
        let production = &source;

        if read_side.contains(file_name) && contains_direct_sqlx(production) {
            unexpected.push(format!(
                "read-side service contains direct SQLx: {relative}"
            ));
        } else if !allowlist.contains(relative.as_str()) && contains_direct_sqlx(production) {
            unexpected.push(format!("new application SQLx exception: {relative}"));
        }
    }

    assert!(unexpected.is_empty(), "{unexpected:#?}");
}

#[test]
fn application_ports_do_not_leak_sqlx_types() {
    let ports_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/application/ports");
    let mut files = Vec::new();
    visit_rust_files(&ports_root, &mut files);
    let leaking = files
        .into_iter()
        .filter_map(|path| {
            let source = fs::read_to_string(&path).ok()?;
            contains_direct_sqlx(&source).then(|| path.display().to_string())
        })
        .collect::<Vec<_>>();

    assert!(
        leaking.is_empty(),
        "application ports leak SQLx: {leaking:#?}"
    );
}

#[test]
fn production_orchestrator_application_sqlx_is_zero() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/application/production_orchestrator_service.rs");
    let source =
        fs::read_to_string(path).expect("production orchestrator service should be readable");
    assert!(
        !contains_direct_sqlx(&source),
        "PRODUCTION_ORCHESTRATOR_APPLICATION_SQLX=0"
    );
}
