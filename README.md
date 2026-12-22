# werkright agent

The werkright agent connects your own AI assistant to your [werkright](https://werkright.com) account. Today it keeps your application tracker. Next it runs job site flows in your own browser (checking that you are signed in, reading your profile, filling and sending applications). Nothing is ever sent to a site without you approving the exact text first.

```sh
werkright login     # connect the agent to your werkright account, you approve it in the browser once
werkright mcp       # MCP server on stdio, for AI assistants that start it as a subprocess
werkright status    # versions and what this machine is missing
werkright doctor    # checks this machine, non zero exit when something is missing
```

Add it to Claude Code with `claude mcp add werkright -- werkright mcp`.

## How it works

- One binary. Every feature is an MCP tool, the CLI commands are for people.
- Sign in to your werkright account through OAuth. The agent never sees passwords for job sites.
- Planned: site flows come from the werkright API, signed, one site at a time, and run in the sitedriver engine. A fix to a site reaches you on the next run without updating the agent.
- Planned: a werkright profile in your installed Chrome or Edge, separate from your everyday one, without an extension. You sign in to the job sites there once.
- Before any submit the agent shows you the exact values and waits for your OK. Every run is recorded, so a problem you report can be replayed and fixed.

## Status

MCP server, `status`, `doctor`, `login` and the application tracker work. Your assistant lists, saves and syncs your applications and adds steps it finds in your mail. A mail is identified by a hash of its Message-ID made on your machine, the mail itself is never sent. You see the result on the Applications page of werkright.com. Next are fetching signed site flows, the browser profile, and the flow tools (signed in check, profile, apply). `doctor` still looks for the native messaging host of an earlier plan.

AGPL-3.0-only.
