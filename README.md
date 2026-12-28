# werkright agent

The werkright agent connects your own AI assistant to your [werkright](https://werkright.com) account. It keeps your application tracker and fills job applications in a browser on your machine. Nothing is ever sent to a site without you approving the exact values first.

## Install

For Claude Desktop download [werkright.mcpb](https://github.com/werkright/werkright-agent/releases/latest/download/werkright.mcpb) and open it, no terminal needed. Then write "Connect werkright". For everything else:

```sh
brew install werkright/tap/werkright        # macOS and Linux
yay -S werkright-bin                        # Arch

# Fedora, RHEL 10 and relatives
sudo dnf install https://github.com/werkright/werkright-agent/releases/latest/download/werkright-linux-x64.rpm

# Debian 12, Ubuntu 22.04 and later
curl -fLO https://github.com/werkright/werkright-agent/releases/latest/download/werkright-linux-x64.deb
sudo apt install ./werkright-linux-x64.deb
```

```powershell
scoop bucket add werkright https://github.com/werkright/scoop-bucket; scoop install werkright
```

The packages for arm64 and the plain binaries are in the [newest release](https://github.com/werkright/werkright-agent/releases/latest).

## Updates

The agent never replaces itself, your package manager does. The `.deb` and the `.rpm` add our signed source `packages.werkright.com` for that, `/etc/apt/sources.list.d/werkright.sources` or `/etc/yum.repos.d/werkright.repo`, so `apt upgrade` and `dnf upgrade` bring new versions.

Once a day the agent reads the newest version's number from packages.werkright.com, without sending anything about you. `werkright status` and the pages in your browser then say how to update. Set `WERKRIGHT_NO_UPDATE_CHECK=1` to turn that off.

Every file of a release is built on GitHub and can be checked with `gh attestation verify <file> --repo werkright/werkright-agent`. The packages are signed with the key `B682 F0FC 5C9E D854 3B3E 67CF 1526 3B67 D669 2701`.

## Use

```sh
werkright login     # connect the agent to your werkright account, you approve it in the browser once
werkright mcp       # MCP server on stdio, for AI assistants that start it as a subprocess
werkright status    # versions and what this machine is missing, non zero exit when something is
werkright daily     # the last daily run, non zero exit when none finished in the last day
```

Add it to Claude Code with `claude mcp add werkright -- werkright mcp`.

## How it works

- One binary. Every feature is an MCP tool, the CLI commands are for people.
- Sign in to your werkright account through OAuth. The agent never sees passwords for job sites.
- What to do on a job site comes from the werkright API as a site flow, signed, one site at a time, and runs in the [sitedriver](https://github.com/werkright/sitedriver) engine. The agent runs nothing that is not signed by werkright. A fix to a site reaches you on the next run without updating the agent.
- It starts your installed Chrome, Edge, Brave or Chromium with a profile of its own, separate from your everyday one and without an extension. You sign in to a job site there once, by hand.
- Before anything is sent a page opens in your everyday browser with every value. It is sent only when you press the button there, with the files as they were when the page opened. The page stays and says whether it was sent. A dry run stops before that step.
- When a form fails, the page that says so offers you a report with the last steps and the place in the instructions. It is made on your machine without your answers and files, you see the exact text first, and it is sent only when you press the button. When you connect the agent it asks once whether failures may be reported by themselves, those leave out the page and the message. `werkright reports off` ends that.
- A mail that moves an application is identified by a hash of its Message-ID made on your machine, the mail itself is never sent.

- What you approved is written down on your machine before it is sent, in the agent's folder under `sent`. An application to a job you applied to before is refused unless you ask for it again.
- One assistant at a time uses the agent's browser. When you close the assistant, a page nobody answered ends, an approved application is finished first.

## Tools

| Tool | What it does |
|---|---|
| `job_search`, `job_get` | finds open jobs by title and filters and reads the full ads |
| `guide` | tells your assistant how to match jobs, improve a CV and write a letter without inventing anything |
| `daily_start`, `daily_done`, `daily_decide`, `daily_profile` | a daily run by your own assistant: replies in your mail, new jobs, a few drafts and a report. It sends nothing, and your wishes, reports and suggestions stay on your machine |
| `document_pdf` | turns the CV or letter your assistant wrote into a PDF, on your machine |
| `job_questions` | what a job's application form asks, for a job by its number or page on werkright |
| `job_apply` | fills the form and sends it after your approval, or stops before it as a dry run |
| `run_result` | how a run that waited for you ended |
| `plan_status`, `plan_subscribe`, `plan_cancel` | shows your werkright plan, opens its payment page, where only you can pay, and cancels it |
| `next_steps` | what is open for you: drafts, follow ups, steps found in mail, new jobs of your saved searches |
| `suggest_improvement` | offers you to send werkright an idea, you read the exact text and press the button |
| `report_problem` | offers you to report the last failed form, you read the text and press the button |
| `site_sign_in`, `site_signed_in` | you sign in to a job site by hand, or the agent checks that you are |
| `site_sign_up_questions`, `site_sign_up` | what a job site asks for a new account, then the filled form, you type the password, accept the terms and press register |
| `site_profile`, `site_update_profile` | reads your profile on a job site and changes the fields you approve, old and new value side by side |
| `applications_list`, `application_get`, `application_save`, `application_add_events`, `applications_sync` | your application tracker on werkright.com |
| `account_sign_in` | connects the agent to your werkright account, you approve it in your browser |
| `status` | versions and what this machine is missing |

It fills in the forms of Personio, Teamtailor, Recruitee, Greenhouse, Ashby, Lever, JOIN, softgarden, onlyfy, SmartRecruiters, rexx systems, Workable, d.vinci, BambooHR, Pinpoint, Talos360, HR4YOU and Coveto, and those of several freelance agencies. Setup for each system is on [werkright.com](https://werkright.com/en/get-agent). Accounts and profiles work on JOIN and on several job boards and freelance agencies.

AGPL-3.0-only.
