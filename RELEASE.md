# DB MCP Tools v1.0.17

DB MCP Tools **1.0.17** supports more SQL Server queries and adds desktop notification actions.

## Highlights

- SQL Server queries can use derived tables, table value constructors, and `APPLY` in more forms. The MCP Server checks referenced tables and columns and applies configured Mask rules.
- SQL approval notifications offer one-time approval and denial. On Windows, use the buttons while the banner is visible.
- Requests completed without approval trigger a system notification by default. Manage this preference per profile in Settings → General.

## Downloads

| File                                                         | Purpose                                               |
| ------------------------------------------------------------ | ----------------------------------------------------- |
| `db-mcp-tools-client-bundled-1.0.17-windows-amd64.setup.exe` | Desktop client with MCP Server 1.0.17                 |
| `db-mcp-tools-client-none-1.0.17-windows-amd64.setup.exe`    | Desktop client for a separately maintained MCP Server |
| `dbmcp-server-1.0.17-windows-amd64.zip`                      | MCP Server, CLI, and STDIO Bridge                     |
| `SHA256SUMS`                                                 | Release attachment checksums                          |

Client build manifests and `source-maps.zip` are also attached. Installers are unsigned. Public packages include PostgreSQL, MySQL, and SQL Server drivers. DM8 is available through an optional local build.

## Upgrading

Update both the desktop client and MCP Server to 1.0.17 to receive notifications for requests completed without approval. The bundled Windows installer updates managed local MCP Servers. Independently maintained servers use the standalone server package. The minimum client API compatibility remains 1.0.2.

See the [user guide](docs/user-guide.md), [SQL support](docs/dependencies.md#sql-and-database-boundaries), and [changelog](CHANGELOG.md).
