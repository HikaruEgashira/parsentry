import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { collect } from '../src/core.mjs';

const example = fileURLToPath(new URL('../../examples/change-control/', import.meta.url));
const readJson = path => JSON.parse(readFileSync(path, 'utf8'));
const token = randomBytes(32).toString('hex');
assert.ok(process.env.PARSENTRY_TLA2TOOLS, 'Set PARSENTRY_TLA2TOOLS to a local tla2tools.jar to prevent downloads');
const root = mkdtempSync(join(tmpdir(), 'collector-smoke-'));
try {
  const model = join(root, 'model');
  cpSync(join(example, 'model'), model, { recursive: true });
  const path = join(model, 'threat-model.json');
  const definition = readJson(path);
  const requirement = 'CC-02.02';
  const trace = definition.traceability.find(entry => entry.requirement === requirement);
  trace.checks = [{ id: 'access-review', kind: 'snapshot', file: 'facts.json',
    pointer: '/facts/approved', equals: true, max_age: '1h' }];
  writeFileSync(path, JSON.stringify(definition));

  for (const [approved, expected] of [[true, 'Passed'], [false, 'Failed'], [null, 'Needs Review']]) {
    const input = { source: 'ledger', observed_at: Math.floor(Date.now() / 1000), facts: { approved } };
    const request = new Request('https://collector.invalid/v1/evidence', {
      method: 'POST',
      headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
      body: JSON.stringify(input),
    });
    const writes = [];
    const response = await collect(request, {
      token,
      async put(key, bytes) { writes.push(JSON.parse(Buffer.from(bytes).toString('utf8'))); },
    });
    assert.ok(response.ok, `Collector returned ${response.status}`);
    assert.equal(writes.length, 1);
    const { payload } = writes[0];
    assert.deepEqual(payload, input);
    writeFileSync(join(model, 'facts.json'), JSON.stringify(payload));

    const work = join(root, `scan-${approved}`);
    execFileSync(process.env.PARSENTRY_BIN || 'parsentry', [
      'scan', '--no-agent', '--model', model, '--workdir', work, join(example, 'catalog.yaml'),
    ], { env: { ...process.env, PARSENTRY_HOME: join(root, 'home') } });
    const evaluation = readJson(join(work, 'evaluation.json'));
    const entry = evaluation.find(item => item.requirement === requirement);
    assert.equal(entry?.result, expected, `approved=${approved}: ${entry?.result} != ${expected}`);
    console.log(`approved=${approved}: ${entry.result}`);
  }
} finally {
  rmSync(root, { recursive: true, force: true });
}
