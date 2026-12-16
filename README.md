# werkright agent

The werkright agent runs job site flows in your own browser: checking that you are signed in, reading your profile, filling and sending applications. Your AI assistant drives it through MCP, and nothing is ever sent to a site without you approving the exact text first.

```sh
werkright mcp       # MCP server on stdio, for AI assistants that start it as a subprocess
werkright status    # versions and what this machine is missing
werkright doctor    # checks Chrome and the browser extension bridge, non zero exit when something is missing
```

Add it to Claude Code with `claude mcp add werkright -- werkright mcp`.

## How it works

- One binary. Every feature is an MCP tool, the CLI commands are for people.
- Sign in to your werkright account through OAuth. The agent never sees passwords for job sites, you stay signed in to those in your own Chrome.
- Site flows come from the werkright API, signed, one site at a time, and run in the sitedriver engine. A fix to a site reaches you on the next run without updating the agent.
- The browser extension connects your Chrome to the agent through native messaging. You choose which sites it may use.
- Before any submit the agent shows you the exact values and waits for your OK. Every run is recorded, so a problem you report can be replayed and fixed.

## Status

MCP server, `status` and `doctor` work. Next are OAuth sign in against the werkright API, fetching signed site flows, the extension with its native messaging host, and the flow tools (signed in check, profile, apply).

AGPL-3.0-only.
