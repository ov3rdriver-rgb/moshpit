#!/usr/bin/env node
// `moshpit-mcp`: an MCP server (stdio) that drives a running Moshpit app through its control API. Tools are the
// project commands (generated from the app's command registry) plus state, render, recipes and project files.
// The app writes its port and token to ~/.moshpit/control.json (MOSHPIT_CONTROL_FILE overrides it).
import { Server } from '@modelcontextprotocol/sdk/server/index.js';
import { StdioServerTransport } from '@modelcontextprotocol/sdk/server/stdio.js';
import { CallToolRequestSchema, ListToolsRequestSchema } from '@modelcontextprotocol/sdk/types.js';
import { readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';

const controlFile = process.env.MOSHPIT_CONTROL_FILE ?? join(homedir(), '.moshpit', 'control.json');
const NOT_RUNNING = 'Moshpit is not running (or its control API is off). Open the app, then try again.';

// ---------- the control API client ----------

let socket = null, nextId = 1;
const pending = new Map();

async function connect() {
  if (socket?.readyState === 1) return socket;
  let info;
  try {
    info = JSON.parse(readFileSync(controlFile, 'utf8'));
  } catch {
    throw new Error(NOT_RUNNING);
  }
  socket = await new Promise((resolve, reject) => {
    const ws = new WebSocket(`ws://127.0.0.1:${info.port}/?token=${info.token}`);
    ws.onopen = () => resolve(ws);
    ws.onerror = () => reject(new Error(NOT_RUNNING));
    ws.onmessage = (e) => {
      const msg = JSON.parse(String(e.data)), p = pending.get(msg.id);
      if (!p) return;
      pending.delete(msg.id);
      if (msg.error) p.reject(new Error(msg.error.message));
      else p.resolve(msg.result);
    };
    ws.onclose = () => {
      for (const p of pending.values()) p.reject(new Error('Moshpit closed the connection.'));
      pending.clear();
      socket = null;
    };
  });
  return socket;
}

async function rpc(method, params = {}) {
  const ws = await connect(), id = nextId++;
  return new Promise((resolve, reject) => {
    pending.set(id, { resolve, reject });
    ws.send(JSON.stringify({ jsonrpc: '2.0', id, method, params }));
  });
}

// ---------- tools ----------

/** An ArgSpec (packages/project commands.ts) as JSON Schema. */
function schemaOf(spec) {
  const d = { description: spec.description };
  switch (spec.type) {
    case 'string': return { ...d, type: 'string' };
    case 'boolean': return { ...d, type: 'boolean' };
    case 'number':
    case 'integer': return { ...d, type: spec.type, ...(spec.min !== undefined ? { minimum: spec.min } : {}), ...(spec.max !== undefined ? { maximum: spec.max } : {}) };
    case 'enum': return { ...d, type: 'string', enum: [...spec.options] };
    default: return { description: `${spec.description}. Shape: ${spec.shape}` };
  }
}

const obj = (properties = {}, required = []) => ({ type: 'object', properties, required });
const STATIC = [
  { name: 'get_state', description: 'The open project: media, comps, tracks, clips (with effect chains and params), triggers, the current frame and selection. Read this first to get ids.', inputSchema: obj(), method: 'state' },
  { name: 'render_frame', description: 'Render a frame of the current comp and return it as a PNG image (or write it to `out`).', inputSchema: obj({ frame: { type: 'integer', description: 'Frame (default: the playhead)' }, size: { type: 'integer', description: 'Long side in px (default: the comp\'s)' }, out: { type: 'string', description: 'Write the PNG here instead of returning it' } }), method: 'render' },
  { name: 'list_effects', description: 'Every effect type with its label and param keys.', inputSchema: obj(), method: 'effects' },
  { name: 'list_recipes', description: 'The recipe names.', inputSchema: obj(), method: 'recipes' },
  { name: 'set_param', description: 'Set an effect parameter (undoable).', inputSchema: obj({ effect: { type: 'string', description: 'Effect instance id' }, key: { type: 'string', description: 'Param key' }, value: { description: 'Value' } }, ['effect', 'key', 'value']), method: 'setParam' },
  { name: 'load_recipe', description: 'Replace a clip\'s base mix and chain with a recipe (default: the selected clip).', inputSchema: obj({ recipe: { type: 'string', description: 'Recipe name' }, clip: { type: 'string', description: 'Clip id' } }, ['recipe']), method: 'loadRecipe' },
  { name: 'trigger', description: 'A manual hit: "reseed" the comp, or "toggle" an effect on or off.', inputSchema: obj({ action: { type: 'string', enum: ['reseed', 'toggle'], description: 'What to do' }, effect: { type: 'string', description: 'Effect id (toggle)' } }), method: 'trigger' },
  { name: 'seek', description: 'Move the playhead.', inputSchema: obj({ frame: { type: 'integer', description: 'Frame' } }, ['frame']), method: 'seek' },
  { name: 'undo', description: 'Undo the last edit.', inputSchema: obj(), method: 'undo' },
  { name: 'redo', description: 'Redo.', inputSchema: obj(), method: 'redo' },
  { name: 'open_project', description: 'Open a .mosh project file.', inputSchema: obj({ path: { type: 'string', description: 'Path to the .mosh file' } }, ['path']), method: 'open' },
  { name: 'save_project', description: 'Save the project (pass path the first time, or to save elsewhere).', inputSchema: obj({ path: { type: 'string', description: 'Path to save to' } }), method: 'save' },
];

/** The project commands as tools (when the app is running), e.g. `cmd_effect_add`. */
async function commandTools() {
  try {
    const cmds = await Promise.race([rpc('commands'), new Promise((_, rej) => setTimeout(() => rej(new Error('timeout')), 3000))]);
    return cmds.map((c) => ({
      name: `cmd_${c.name.replace(/\./g, '_')}`,
      description: `${c.description} (command ${c.name}, undoable)`,
      inputSchema: obj(Object.fromEntries(Object.entries(c.args).map(([k, s]) => [k, schemaOf(s)])), Object.entries(c.args).filter(([, s]) => !s.optional).map(([k]) => k)),
      command: c.name,
    }));
  } catch {
    return [];
  }
}

let tools = STATIC;
const server = new Server({ name: 'moshpit', version: '0.1.0' }, { capabilities: { tools: {} } });

server.setRequestHandler(ListToolsRequestSchema, async () => {
  tools = [...STATIC, ...(await commandTools())];
  return { tools: tools.map(({ name, description, inputSchema }) => ({ name, description, inputSchema })) };
});

server.setRequestHandler(CallToolRequestSchema, async (req) => {
  const { name, arguments: args = {} } = req.params;
  const tool = tools.find((t) => t.name === name) ?? (await commandTools()).find((t) => t.name === name);
  if (!tool) return { isError: true, content: [{ type: 'text', text: `Unknown tool ${name}.` }] };
  try {
    const result = tool.command ? await rpc('run', { name: tool.command, args }) : await rpc(tool.method, args);
    if (tool.method === 'render' && result?.png)
      return { content: [{ type: 'image', data: result.png, mimeType: 'image/png' }, { type: 'text', text: `${result.width}×${result.height}` }] };
    return { content: [{ type: 'text', text: result === null || result === undefined ? 'ok' : JSON.stringify(result, null, 2) }] };
  } catch (e) {
    return { isError: true, content: [{ type: 'text', text: e instanceof Error ? e.message : String(e) }] };
  }
});

await server.connect(new StdioServerTransport());
