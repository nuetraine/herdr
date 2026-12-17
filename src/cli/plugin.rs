use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use super::projection::{self, ParseError};
use crate::api::schema::{
    InstalledPluginInfo, Method, PluginLinkParams, PluginListParams, PluginSourceKind,
    PluginUnlinkParams, Request, ResponseResult, SuccessResponse,
};

pub(crate) mod bindings;

pub(crate) fn command() -> clap::Command {
    bindings::command()
}

pub(super) fn run_plugin_command(args: &[String]) -> std::io::Result<i32> {
    match args.first().map(String::as_str) {
        Some("install") | Some("update") => {
            eprintln!("error: online plugin install/update is disabled in this intranet build; use `herdr plugin link <local-path>`");
            return Ok(2);
        }
        Some("uninstall") => return plugin_uninstall(&args[1..]),
        Some("config-dir") => return plugin_config_dir_command(&args[1..]),
        _ => {}
    }
    let (method, json) = match projection::parse(
        command().bin_name("herdr plugin"),
        args,
        bindings::from_matches,
    ) {
        Ok(parsed) => parsed,
        Err(ParseError::Io(error)) => return Err(error),
        Err(ParseError::Usage(message)) => {
            eprintln!("{message}");
            return Ok(2);
        }
        Err(ParseError::Clap(error)) => return super::print_clap_error(&error),
    };
    match method {
        Method::PluginLink(params) => plugin_link(params),
        Method::PluginList(params) => plugin_list(params, json),
        method => print_plugin_response(method),
    }
}

fn plugin_link(params: PluginLinkParams) -> std::io::Result<i32> {
    let response = match super::send_request(&Request {
        id: "cli:plugin".into(),
        method: Method::PluginLink(params.clone()),
    }) {
        Ok(response) => response,
        Err(err) if is_connection_error(&err) => offline_plugin_link_response(&params)?,
        Err(err) => return Err(err),
    };
    super::print_response(&response)
}

fn plugin_config_dir_command(args: &[String]) -> std::io::Result<i32> {
    let Some(plugin_id) = args.first() else {
        eprintln!("usage: herdr plugin config-dir <plugin_id>");
        return Ok(2);
    };
    if args.len() != 1 {
        eprintln!("usage: herdr plugin config-dir <plugin_id>");
        return Ok(2);
    }
    let path = crate::plugin_paths::plugin_config_dir(plugin_id);
    crate::plugin_paths::ensure_plugin_user_dirs(plugin_id)?;
    println!("{}", path.display());
    Ok(0)
}

fn plugin_list(params: PluginListParams, json: bool) -> std::io::Result<i32> {
    let response = match super::send_request(&Request {
        id: "cli:plugin".into(),
        method: Method::PluginList(params.clone()),
    }) {
        Ok(response) => response,
        Err(err) if is_connection_error(&err) => offline_plugin_list_response(&params)?,
        Err(err) => return Err(err),
    };
    if json {
        return super::print_response(&response);
    }
    print_plugin_list_human(&response)
}

fn plugin_uninstall(args: &[String]) -> std::io::Result<i32> {
    let Some(target) = args.first() else {
        eprintln!("usage: herdr plugin uninstall <plugin_id>");
        return Ok(2);
    };
    if args.len() != 1 {
        eprintln!("usage: herdr plugin uninstall <plugin_id>");
        return Ok(2);
    }

    let plugin_id = target.clone();
    match super::send_request(&Request {
        id: "cli:plugin".into(),
        method: Method::PluginUnlink(PluginUnlinkParams {
            plugin_id: plugin_id.clone(),
        }),
    }) {
        Ok(response) => {
            if response.get("error").is_some() {
                return super::print_response(&response);
            }
            if response["result"]["removed"].as_bool() == Some(false) {
                eprintln!("plugin not installed: {target}");
                return Ok(1);
            }
        }
        Err(err) if is_connection_error(&err) => {
            let (removed, _) = crate::persist::plugin_registry::update(|plugins| {
                let before = plugins.len();
                plugins.retain(|plugin| plugin.plugin_id != plugin_id);
                before != plugins.len()
            })?;
            if !removed {
                eprintln!("plugin not installed: {target}");
                return Ok(1);
            }
        }
        Err(err) => return Err(err),
    }

    println!("Uninstalled {plugin_id}.");
    Ok(0)
}

fn normalize_plugin_path_arg(value: &str) -> std::io::Result<String> {
    let path = crate::worktree::expand_tilde_path(value);
    let absolute = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()?.join(path)
    };
    Ok(absolute.display().to_string())
}

fn load_cli_plugin_manifest(path: &Path, enabled: bool) -> std::io::Result<InstalledPluginInfo> {
    crate::app::load_plugin_manifest(&path.display().to_string(), enabled)
        .map_err(|(_, message)| std::io::Error::other(message))
}

fn persist_plugin_offline(
    plugin: &InstalledPluginInfo,
    preserve_enabled: bool,
) -> std::io::Result<()> {
    crate::plugin_paths::ensure_plugin_user_dirs(&plugin.plugin_id)?;
    crate::persist::plugin_registry::update(|plugins| {
        let mut plugin = plugin.clone();
        if preserve_enabled {
            if let Some(existing) = plugins
                .iter()
                .find(|entry| entry.plugin_id == plugin.plugin_id)
            {
                plugin.enabled = existing.enabled;
            }
        }
        plugins.retain(|entry| entry.plugin_id != plugin.plugin_id);
        plugins.push(plugin);
    })?;
    Ok(())
}

fn offline_plugin_link_response(params: &PluginLinkParams) -> std::io::Result<serde_json::Value> {
    let plugin = load_cli_plugin_manifest(Path::new(&params.path), params.enabled)?;
    persist_plugin_offline(&plugin, false)?;
    serde_json::to_value(SuccessResponse {
        id: "cli:plugin".into(),
        result: ResponseResult::PluginLinked { plugin },
    })
    .map_err(std::io::Error::other)
}

fn offline_plugin_list_response(params: &PluginListParams) -> std::io::Result<serde_json::Value> {
    let entries = crate::persist::plugin_registry::load();
    let mut plugins =
        crate::persist::plugin_registry::reload_manifests(entries, |path, enabled| {
            crate::app::load_plugin_manifest(path, enabled).map_err(|(_, msg)| msg)
        })
        .into_iter()
        .filter(|plugin| {
            params
                .plugin_id
                .as_deref()
                .is_none_or(|plugin_id| plugin.plugin_id == plugin_id)
        })
        .collect::<Vec<_>>();
    plugins.sort_by(|a, b| a.plugin_id.cmp(&b.plugin_id));
    serde_json::to_value(SuccessResponse {
        id: "cli:plugin".into(),
        result: ResponseResult::PluginList { plugins },
    })
    .map_err(std::io::Error::other)
}

fn print_plugin_list_human(response: &serde_json::Value) -> std::io::Result<i32> {
    if response.get("error").is_some() {
        return super::print_response(response);
    }
    let parsed: SuccessResponse =
        serde_json::from_value(response.clone()).map_err(std::io::Error::other)?;
    let ResponseResult::PluginList { plugins } = parsed.result else {
        return super::print_response(response);
    };
    if plugins.is_empty() {
        println!("No plugins installed.");
        return Ok(0);
    }
    println!(
        "{} plugin{} installed:",
        plugins.len(),
        if plugins.len() == 1 { "" } else { "s" }
    );
    for plugin in plugins {
        let enabled = if plugin.enabled {
            "enabled"
        } else {
            "disabled"
        };
        let warning = if plugin.warnings.is_empty() {
            String::new()
        } else {
            format!("; {} warning(s)", plugin.warnings.len())
        };
        println!(
            "- {} ({}) {} [{}{}]",
            plugin.plugin_id,
            plugin.name,
            enabled,
            source_display(&plugin),
            warning
        );
        println!(
            "  config: {}",
            crate::plugin_paths::plugin_config_dir(&plugin.plugin_id).display()
        );
        for warning in plugin.warnings {
            println!("  warning: {warning}");
        }
    }
    Ok(0)
}

fn source_display(plugin: &InstalledPluginInfo) -> String {
    match plugin.source.kind {
        PluginSourceKind::Github => format!("local:{}", plugin.plugin_root),
        PluginSourceKind::Local => format!("local:{}", plugin.plugin_root),
    }
}

fn is_connection_error(err: &std::io::Error) -> bool {
    // A `server_not_running` marker is a connect failure for recovery purposes:
    // treating it as a connection error lets plugin commands fall back to the
    // offline registry. The marker carries (but does not print) a friendly
    // response, so recovering here prints nothing.
    super::server_not_running_was_reported(err)
        || matches!(
            err.kind(),
            std::io::ErrorKind::NotFound
                | std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::BrokenPipe
        )
}

fn print_plugin_response(method: Method) -> std::io::Result<i32> {
    super::print_response(&super::send_request(&Request {
        id: "cli:plugin".into(),
        method,
    })?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_plugin_id(label: &str) -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        format!("test.{label}.{}.{nanos}", std::process::id())
    }

    #[test]
    fn online_plugin_install_and_update_are_disabled() {
        assert!(command().find_subcommand("install").is_none());
        assert!(command().find_subcommand("update").is_none());
        assert!(command().find_subcommand("link").is_some());
        assert!(command().find_subcommand("list").is_some());
        assert!(command().find_subcommand("unlink").is_some());

        assert_eq!(
            run_plugin_command(&["install".into(), "owner/repo".into()]).unwrap(),
            2
        );
        assert_eq!(run_plugin_command(&["update".into()]).unwrap(), 2);
    }

    #[test]
    fn local_offline_plugin_loads_and_validates() {
        let plugin_id = unique_plugin_id("local-offline");
        let root = std::env::temp_dir().join(format!("herdr-local-plugin-{}", plugin_id));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("herdr-plugin.toml"),
            format!(
                r#"
schema_version = 1
id = "{plugin_id}"
name = "Local Offline Plugin"
version = "0.1.0"
min_herdr_version = "0.1.0"

[[actions]]
id = "ping"
label = "Ping"
command = ["echo", "pong"]
"#
            ),
        )
        .unwrap();

        let loaded = load_cli_plugin_manifest(&root, true).unwrap();
        assert_eq!(loaded.plugin_id, plugin_id);
        assert_eq!(loaded.source.kind, PluginSourceKind::Local);
        assert_eq!(loaded.actions.len(), 1);
        assert_eq!(loaded.actions[0].id, "ping");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cli_user_dir_creation_seeds_legacy_config_before_printing_config_dir() {
        let plugin_id = unique_plugin_id("legacy-config");
        let config_dir = crate::plugin_paths::plugin_config_dir(&plugin_id);
        let state_dir = crate::plugin_paths::plugin_state_dir(&plugin_id);
        let legacy_dir = crate::config::config_dir().join("plugins").join(&plugin_id);
        let _ = std::fs::remove_dir_all(&config_dir);
        let _ = std::fs::remove_dir_all(&state_dir);
        let _ = std::fs::remove_dir_all(&legacy_dir);
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::write(legacy_dir.join(".env"), "TOKEN=legacy\n").unwrap();

        assert_eq!(
            plugin_config_dir_command(std::slice::from_ref(&plugin_id)).unwrap(),
            0
        );

        assert_eq!(
            std::fs::read_to_string(config_dir.join(".env")).unwrap(),
            "TOKEN=legacy\n"
        );

        let _ = std::fs::remove_dir_all(config_dir);
        let _ = std::fs::remove_dir_all(state_dir);
        let _ = std::fs::remove_dir_all(legacy_dir);
    }
}
