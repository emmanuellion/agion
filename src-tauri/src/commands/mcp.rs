//! What the MCP servers offer the interface: tools, prompts, resources, sign-in.

use base64::Engine as _;
use tauri::State;

use crate::state::AppState;

/// Starts an MCP server from the settings form and lists its tools.
#[tauri::command]
pub async fn mcp_list_tools(
    server: crate::config::McpServer,
) -> Result<Vec<crate::mcp::McpTool>, String> {
    crate::mcp::list_tools(&server).await
}

/// The servers of the settings and those of the plugins.
async fn all_servers(state: &AppState) -> Vec<crate::config::McpServer> {
    let mut cfg = state.config.read().await.clone();
    crate::plugins::apply(&mut cfg, &state.paths.data_dir);
    cfg.tools.mcp_servers
}

/// What the prompt menu of the composer shows: the prompts found, and why a
/// server gave none.
#[derive(serde::Serialize)]
pub struct McpPrompts {
    pub prompts: Vec<crate::mcp::McpPrompt>,
    pub errors: Vec<String>,
}

/// Prompts offered by the MCP servers of the settings. Starts the ones not
/// running yet.
#[tauri::command]
pub async fn mcp_list_prompts(state: State<'_, AppState>) -> Result<McpPrompts, String> {
    let servers = all_servers(&state).await;
    let (prompts, errors) = crate::mcp::list_prompts(&servers).await;
    Ok(McpPrompts { prompts, errors })
}

/// The text of one prompt, written by its server from the arguments given.
/// Resources of the MCP servers, and why a server gave none.
#[derive(serde::Serialize)]
pub struct McpResources {
    pub resources: Vec<crate::mcp::McpResource>,
    pub errors: Vec<String>,
}

/// Resources the user can join to a message.
#[tauri::command]
pub async fn mcp_list_resources(state: State<'_, AppState>) -> Result<McpResources, String> {
    let servers = all_servers(&state).await;
    let (resources, errors) = crate::mcp::list_user_resources(&servers).await;
    Ok(McpResources { resources, errors })
}

/// A resource as a file: its name and its content in base64, which the
/// interface joins to the message like a pasted file.
#[derive(serde::Serialize)]
pub struct ResourceFile {
    pub name: String,
    pub data: String,
}

#[tauri::command]
pub async fn mcp_read_resource(
    state: State<'_, AppState>,
    server: String,
    uri: String,
    title: String,
) -> Result<ResourceFile, String> {
    let servers = all_servers(&state).await;
    let (name, bytes) = crate::mcp::fetch_resource(&servers, &server, &uri, &title).await?;
    Ok(ResourceFile {
        name,
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

#[tauri::command]
pub async fn mcp_get_prompt(
    state: State<'_, AppState>,
    server: String,
    name: String,
    arguments: std::collections::BTreeMap<String, String>,
) -> Result<String, String> {
    let servers = all_servers(&state).await;
    crate::mcp::get_prompt(&servers, &server, &name, &arguments).await
}

/// Signs in to an http MCP server: the browser opens on its sign-in page.
#[tauri::command]
pub async fn mcp_connect(
    app: crate::AppHandle,
    state: State<'_, AppState>,
    server: crate::config::McpServer,
) -> Result<crate::mcp_oauth::Status, String> {
    crate::mcp_oauth::connect(&server, &state.http, |url| {
        #[cfg(feature = "server")]
        return crate::remote::show_sign_in(&app, url);
        #[cfg(not(feature = "server"))]
        {
            let _ = &app;
            open::that(url).map_err(|e| format!("navigateur impossible à ouvrir : {e}"))
        }
    })
    .await
}

#[tauri::command]
pub async fn mcp_disconnect(server: crate::config::McpServer) -> Result<(), String> {
    crate::mcp_oauth::disconnect(&server)?;
    crate::mcp::stop(&server.name);
    Ok(())
}

/// Sign-in state of each server, by name.
#[tauri::command]
pub async fn mcp_auth_status(
    servers: Vec<crate::config::McpServer>,
) -> Result<std::collections::HashMap<String, crate::mcp_oauth::Status>, String> {
    Ok(servers
        .iter()
        .map(|server| (server.name.clone(), crate::mcp_oauth::status(server)))
        .collect())
}
