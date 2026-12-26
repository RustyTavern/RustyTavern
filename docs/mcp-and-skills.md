# MCP servers and skills

Both give a model more to work with (EXT-04). They are on Settings, Tools and skills, and belong to the user who adds them. Tool calling itself is in [core-interfaces.md](core-interfaces.md), section 5.

## MCP servers

An [MCP](https://modelcontextprotocol.io) server offers tools. **Add MCP server** contacts it, reads its tools and saves both.

| Kind | Who can add it | What you enter |
|---|---|---|
| At an address | Everyone | The address, and an API key if it needs one |
| A program on the computer RustyTavern runs on | Admins | The program, its arguments (one per line) and environment variables (`NAME=value`) |

- **Every tool starts off.** Open the server's tools and choose Always, Ask first or Off for each, or set them all at once.
- **Addresses need the same approval as model connections.** An address on your own network has to be approved first; the dialog has the button.
- **A server that is down never stops a reply.** Building a prompt never contacts a server. If the model calls a tool that cannot be reached, it is told so and the reply goes on. RustyTavern then waits a minute before it tries that server again.
- **Tools change only when you say so.** The list, names and descriptions are the ones from the last check. **Check again** reads them anew. A new tool starts off.
- **Turning a server off** hides its tools. Deleting it puts it in the trash with its key for 30 days.

### Programs

A program runs as the same system user as RustyTavern and can do whatever that user can. That is why only an admin can add one. If the owner of a program server stops being an admin, it ends within a minute and does not start again.

It starts at the first call and ends after ten minutes without one, when it is changed, or when RustyTavern stops. It gets the variables you enter and a short list of system ones such as `PATH` and `HOME`, not the rest of RustyTavern's environment.

### Keys

API keys and variables are stored in the database and never sent back to a browser; the dialog shows only their names. A key is dropped when the server's address moves to another host, and is refused for a plain `http` address outside your network.

### What works

- Protocol versions 2024-11-05 to 2025-11-25 and 2026-07-28, over Streamable HTTP or standard input and output.
- Tools only, with text results. Pictures, prompts, resources and questions from a server are left out.
- Not the older HTTP+SSE transport with two addresses, and not servers that need an OAuth sign-in.

| Limit | Value |
|---|---|
| Tools per server | 200 |
| Time to connect | 10 seconds, 30 for a program |
| Adding or checking a server | 90 seconds |
| One call | 2 minutes |
| One message | 4 MB |

## Skills

A skill is a folder with a `SKILL.md`: a name and a description between `---` lines, then instructions.

```markdown
---
name: haiku
description: Writes a haiku. Use it when someone asks for a short poem.
---
Count the syllables: 5, 7, 5. See examples/one.md.
```

The model sees the name and description of each skill that is on. When one fits, or when you ask for it by name, it calls `load_skill` and gets the instructions. It can read another file of the folder the same way. The reply shows each load.

- **Add a skill folder** copies the text files into the database; the folder itself is not needed after that. **Add a SKILL.md file** is for a skill of one file, and for phones that cannot choose a folder.
- Pictures and other files that are not text are left out, and so are hidden files. Scripts are stored as text and never run.
- Adding a skill with a name you already have replaces it. The old one goes to the trash.
- A skill has at most 200 files and 2 MB.

## Where the code is

| Part | Look in |
|---|---|
| Protocol, HTTP and programs | `crates/rt-ext/src/mcp/` |
| Reading a skill, `load_skill` | `crates/rt-ext/src/skills.rs` |
| Storage | `crates/rt-store/src/mcp_servers.rs`, `skills.rs` |
| Routes | `crates/rt-server/src/mcp.rs`, `skills.rs` |
| Settings page | `web/src/components/settings/McpServers.svelte`, `Skills.svelte` |
