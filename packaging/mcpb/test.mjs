// test.mjs <bundle>, unpacks it, takes the permission to run away and starts it as Claude Desktop does.
import { spawn, execFileSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, readdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = mkdtempSync(join(tmpdir(), "mcpb-"));
execFileSync("npx", ["--yes", "@anthropic-ai/mcpb@2.1.2", "unpack", process.argv[2], dir], { stdio: "inherit", shell: process.platform === "win32" });
if (process.platform !== "win32") for (const f of readdirSync(join(dir, "server"))) chmodSync(join(dir, "server", f), 0o644);
const manifest = JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8"));
const { platform_overrides = {}, ...common } = manifest.server.mcp_config;
const { command, args } = { ...common, ...platform_overrides[process.platform] };
const at = (s) => s.replaceAll("${__dirname}", dir);
const agent = spawn(at(command), args.map(at), { stdio: ["pipe", "pipe", "inherit"] });
const say = (o) => agent.stdin.write(JSON.stringify({ jsonrpc: "2.0", ...o }) + "\n");
const late = setTimeout(() => { console.error("no answer within 60 seconds"); process.exit(1); }, 60_000);
say({ id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "test", version: "1" } } });
say({ method: "notifications/initialized" });
say({ id: 2, method: "tools/list" });
let read = "";
agent.stdout.on("data", (c) => {
  read += c;
  const answers = read.split("\n").slice(0, -1).map((l) => JSON.parse(l));
  const tools = answers.find((a) => a.id === 2)?.result.tools;
  if (!tools) return;
  const { version } = answers.find((a) => a.id === 1).result.serverInfo;
  console.log(`${process.platform} ${process.arch}: version ${version}, ${tools.length} tools`);
  clearTimeout(late);
  agent.stdin.end();
  if (version !== manifest.version || tools.length === 0) process.exit(1);
});
agent.on("exit", (code) => process.exit(code ?? 1));
