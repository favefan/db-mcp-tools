# DB MCP Tools v1.0.18

Desktop notifications for requests completed without approval now show the Agent-provided explanation when available.

## Downloads

| File                                                         | Purpose                                               |
| ------------------------------------------------------------ | ----------------------------------------------------- |
| `db-mcp-tools-client-bundled-1.0.18-windows-amd64.setup.exe` | Desktop client with MCP Server 1.0.17                 |
| `db-mcp-tools-client-none-1.0.18-windows-amd64.setup.exe`    | Desktop client for a separately maintained MCP Server |
| `dbmcp-server-1.0.17-windows-amd64.zip`                      | Refreshed MCP Server, CLI, and STDIO Bridge           |
| `SHA256SUMS`                                                 | Release attachment checksums                          |

Client build manifests and `source-maps.zip` are also attached. Installers are unsigned. Public packages include PostgreSQL, MySQL, and SQL Server drivers. DM8 is available through an optional local build.

## Upgrading

The desktop app is now 1.0.18. The MCP Server still reports version 1.0.17. The bundled installer refreshes managed local Servers that lack the new notification capability. If you maintain the MCP Server separately, use the refreshed server archive attached to this release to enable request explanations in completion notifications.

See the [user guide](docs/user-guide.md) and [changelog](CHANGELOG.md).
