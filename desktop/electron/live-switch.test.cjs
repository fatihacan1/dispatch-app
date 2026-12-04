const test = require('node:test');
const assert = require('node:assert/strict');
const { applyAgentSwitch, clearPendingSwitches, supportsLivePermission } = require('./live-switch.cjs');

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function makeAgent(overrides = {}) {
  return {
    ready: true,
    atPrompt: true,
    submitting: false,
    inFlight: false,
    answering: false,
    blocked: false,
    screenState: 'idle',
    ...overrides,
  };
}

test('Claude and Codex apply /model and /effort immediately when idle', async () => {
  for (const provider of ['claude', 'codex']) {
    const agent = makeAgent();
    const saved = { stopped: false, template: { provider } };
    const writes = [];
    const events = [];

    const r1 = await applyAgentSwitch({
      name: 'worker',
      agent,
      saved,
      field: 'model',
      value: provider === 'claude' ? 'claude-opus-5-5' : 'gpt-6.1-terra',
      isCurrentAgent: () => true,
      applySlash: (_a, s) => writes.push(s),
      applyPermission: async () => true,
      restart: () => ({ mode: 'restarted' }),
      notify: (ev, payload) => events.push([ev, payload]),
    });
    assert.equal(r1.mode, 'applied');

    const r2 = await applyAgentSwitch({
      name: 'worker',
      agent,
      saved,
      field: 'effort',
      value: 'high',
      isCurrentAgent: () => true,
      applySlash: (_a, s) => writes.push(s),
      applyPermission: async () => true,
      restart: () => ({ mode: 'restarted' }),
      notify: (ev, payload) => events.push([ev, payload]),
    });
    assert.equal(r2.mode, 'applied');
    assert.deepEqual(writes, [
      `/model ${provider === 'claude' ? 'claude-opus-5-5' : 'gpt-6.1-terra'}`,
      '/effort high',
    ]);
    assert.equal(events.length, 2);
    assert.equal(events[0][0], 'agent-setting-applied');
  }
});

test('mid-turn switches queue, coalesce same-field, preserve model+effort, and notify on confirm', async () => {
  const agent = makeAgent({ inFlight: true, atPrompt: false });
  const saved = { stopped: false, template: { provider: 'codex' } };
  const writes = [];
  const events = [];
  const opts = {
    name: 'coder',
    agent,
    saved,
    isCurrentAgent: (_n, a) => a === agent,
    applySlash: (_a, s) => writes.push(s),
    applyPermission: async () => true,
    restart: () => ({ mode: 'restarted' }),
    notify: (ev, payload) => events.push([ev, payload]),
    pollMs: 10,
    maxTries: 50,
  };

  const r1 = await applyAgentSwitch({ ...opts, field: 'model', value: 'gpt-6.1-mini' });
  const r2 = await applyAgentSwitch({ ...opts, field: 'model', value: 'gpt-6.1-terra' });
  const r3 = await applyAgentSwitch({ ...opts, field: 'effort', value: 'xhigh' });

  assert.equal(r1.mode, 'queued');
  assert.equal(r2.mode, 'queued');
  assert.equal(r3.mode, 'queued');
  assert.deepEqual(writes, []);
  assert.deepEqual(events, []);

  // Agent finishes turn and returns to prompt.
  agent.inFlight = false;
  agent.atPrompt = true;
  await sleep(60);
  clearPendingSwitches(agent);

  assert.deepEqual(writes, ['/model gpt-6.1-terra', '/effort xhigh']);
  assert.deepEqual(events, [
    ['agent-setting-applied', { name: 'coder', field: 'model', value: 'gpt-6.1-terra' }],
    ['agent-setting-applied', { name: 'coder', field: 'effort', value: 'xhigh' }],
  ]);
});

test('Claude bypassPermissions switches live (and queues mid-turn); Antigravity bypass restarts', async () => {
  assert.equal(supportsLivePermission('claude', 'bypassPermissions'), true);
  assert.equal(supportsLivePermission('antigravity', 'accept-edits'), true);
  assert.equal(supportsLivePermission('antigravity', 'bypass'), false);
  assert.equal(supportsLivePermission('codex', 'bypass'), false);

  const claudeAgent = makeAgent({ inFlight: true, atPrompt: false });
  const claudeSaved = { stopped: false, template: { provider: 'claude' } };
  const permCalls = [];
  const events = [];

  const queued = await applyAgentSwitch({
    name: 'boss',
    agent: claudeAgent,
    saved: claudeSaved,
    field: 'permission',
    value: 'bypassPermissions',
    isCurrentAgent: () => true,
    applySlash: () => {},
    applyPermission: async (_a, p, perm) => {
      permCalls.push([p, perm]);
      return true;
    },
    restart: () => ({ mode: 'restarted' }),
    notify: (ev, payload) => events.push([ev, payload]),
    pollMs: 10,
    maxTries: 50,
  });
  assert.equal(queued.mode, 'queued');
  assert.deepEqual(permCalls, []);

  claudeAgent.inFlight = false;
  claudeAgent.atPrompt = true;
  await sleep(40);
  clearPendingSwitches(claudeAgent);
  assert.deepEqual(permCalls, [['claude', 'bypassPermissions']]);
  assert.equal(events.length, 1);

  const agyAgent = makeAgent();
  const agySaved = { stopped: false, template: { provider: 'antigravity' } };
  let restarted = 0;
  const agyBypass = await applyAgentSwitch({
    name: 'scout',
    agent: agyAgent,
    saved: agySaved,
    field: 'permission',
    value: 'bypass',
    isCurrentAgent: () => true,
    applySlash: () => {},
    applyPermission: async () => true,
    restart: () => {
      restarted++;
      return { mode: 'restarted' };
    },
  });
  assert.equal(agyBypass.mode, 'restarted');
  assert.equal(restarted, 1);
});

test('stale or stopped agent drops pending switches without writing', async () => {
  let current = makeAgent({ inFlight: true, atPrompt: false });
  const saved = { stopped: false, template: { provider: 'claude' } };
  const writes = [];
  const r = await applyAgentSwitch({
    name: 'boss',
    agent: current,
    saved,
    field: 'model',
    value: 'claude-sonnet-5-5',
    isCurrentAgent: (_n, a) => a === current,
    applySlash: (_a, s) => writes.push(s),
    applyPermission: async () => true,
    restart: () => ({ mode: 'restarted' }),
    pollMs: 10,
    maxTries: 50,
  });
  assert.equal(r.mode, 'queued');
  // Agent gets replaced before becoming idle.
  const old = current;
  current = makeAgent();
  old.inFlight = false;
  old.atPrompt = true;
  await sleep(30);
  assert.deepEqual(writes, []);
});
