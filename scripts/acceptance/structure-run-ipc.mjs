import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';

const [endpoint, caseRoot, sourcePath, reportPath] = process.argv.slice(2);
assert.ok(endpoint && caseRoot && sourcePath && reportPath);
const targets = await fetch(`${endpoint}/json/list`).then(response => response.json());
const page = targets.find(target => target.type === 'page' && target.url.includes('tauri'));
assert.ok(page, 'The production Tauri WebView must be running');
const socket = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  socket.addEventListener('open', resolve, { once: true });
  socket.addEventListener('error', reject, { once: true });
});

async function accept(caseRoot, sourcePath) {
  const evidence = [];
  async function invoke(command, request) {
    try {
      const result = await window.__TAURI_INTERNALS__.invoke(command, request === undefined ? {} : { request });
      evidence.push({ command, request, result });
      return result;
    } catch (error) {
      evidence.push({ command, request, error });
      throw error;
    }
  }
  function check(condition, message) {
    if (!condition) throw new Error(message);
  }
  async function finished(runId) {
    const deadline = Date.now() + 30000;
    while (Date.now() < deadline) {
      const run = await invoke('get_structure_run', { runId });
      if (!['queued', 'running'].includes(run.state)) return run;
      await new Promise(resolve => setTimeout(resolve, 500));
    }
    throw new Error('The production run did not finish within 30 seconds');
  }
  check(await invoke('get_current_case') === null, 'IPC acceptance requires a desktop without an active case');
  const active = await invoke('create_case', { caseRoot, name: 'Structure IPC acceptance' });
  try {
    const imported = await invoke('import_data_source', {
      sourcePath, sourceKind: 'auto', platform: 'linux',
    });
    const importedRun = await finished(imported.runId);
    check(['succeeded', 'partial'].includes(importedRun.state), 'The actual directory import must publish');
    const pageRequest = { runId: imported.runId, limit: 32, pageBytes: 1048576 };
    const activities = await invoke('list_structure_activities', pageRequest);
    const input = activities.entries.map(activity => activity.resultJson && JSON.parse(activity.resultJson))
      .find(result => result?.state === 'observed' || result?.state === 'frozen');
    check(input?.receipt?.capture, 'The bootstrap must expose its actual source capture');
    const namespace = activities.entries.map(activity => JSON.parse(activity.planJson))
      .find(plan => plan.subject?.selector?.kind === 'namespace')?.subject.selector;
    check(namespace, 'The actual import must expose its namespace selector');
    const submission = {
      caseId: active.id,
      inputs: [{ kind: 'registered', capture: input.receipt.capture }],
      targets: [namespace],
      versionSelection: { kind: 'current' },
      goals: ['namespace_query'],
      analysisProfiles: [],
      resourcePolicy: {
        bytes: 1610612736, readers: 2, handles: 64, cpu: 1, ioDomains: 2,
        priority: 'normal', activeWorkItems: 64, pageRows: 512, pageBytes: 1048576,
      },
      adapterHints: [],
    };
    const request = { submissionJson: JSON.stringify(submission), clientRequestKey: 'a12-ipc-plan' };
    const planned = await invoke('plan_structure_run', request);
    const replay = await invoke('plan_structure_run', request);
    check(planned.state === 'queued' && replay.runId === planned.runId, 'Plan replay must retain the run');
    const cancelled = await invoke('cancel_structure_run', { runId: planned.runId, scope: { kind: 'run' } });
    check(cancelled.state === 'cancelled', 'Queued cancellation must persist');
    const retried = await invoke('retry_structure_run', {
      runId: planned.runId, scope: { kind: 'run' }, clientRequestKey: 'a12-ipc-retry',
    });
    check(retried.runId === planned.runId && retried.attemptId !== planned.attemptId,
      'Retry must retain the run and create a new attempt');
    const completed = await finished(retried.runId);
    check(completed.state === 'succeeded', 'The retried actual registered source must succeed');
    const startedPlan = await invoke('plan_structure_run', { ...request, clientRequestKey: 'a12-ipc-start' });
    const started = await invoke('start_structure_run', { runId: startedPlan.runId });
    check(started.runId === startedPlan.runId, 'Start must schedule the planned run');
    check((await finished(started.runId)).state === 'succeeded', 'The started actual source must succeed');
    const query = { ...pageRequest, runId: started.runId };
    const targets = await invoke('list_structure_targets', query);
    const work = await invoke('list_structure_activities', query);
    const events = await invoke('list_structure_run_events', query);
    check(targets.entries.length > 0 && work.entries.length > 0 && events.entries.length > 0,
      'The actual target, activity and event lists must be populated');
    return { status: 'passed', evidence };
  } catch (error) {
    return { status: 'failed', error: error instanceof Error ? error.message : error, evidence };
  } finally {
    if ((await invoke('get_current_case'))?.id === active.id) await invoke('close_case');
    await invoke('delete_case', { caseRoot: `${caseRoot}/Structure IPC acceptance` });
  }
}

let deadline;
try {
  const response = new Promise((resolve, reject) => {
    deadline = setTimeout(() => reject(new Error('IPC acceptance exceeded 90 seconds')), 90000);
    socket.addEventListener('close', () => reject(new Error('The WebView debugger closed')));
    socket.addEventListener('error', reject);
    socket.addEventListener('message', event => {
      const message = JSON.parse(event.data);
      if (message.id === 1) message.error ? reject(message.error) : resolve(message.result);
    });
  });
  socket.send(JSON.stringify({
    id: 1, method: 'Runtime.evaluate',
    params: {
      expression: `(${accept.toString()})(${JSON.stringify(caseRoot)},${JSON.stringify(sourcePath)})`,
      awaitPromise: true, returnByValue: true,
    },
  }));
  const result = await response;
  await writeFile(reportPath, JSON.stringify(result, null, 2));
  assert.ok(!result.exceptionDetails, JSON.stringify(result.exceptionDetails));
  assert.equal(result.result.value.status, 'passed');
  console.log(`Real Tauri IPC acceptance passed: ${result.result.value.evidence.length} command responses`);
} finally {
  clearTimeout(deadline);
  socket.close();
}
