import { invoke } from '@tauri-apps/api/core';
import { closeCase, createCase, getCurrentCase, getDataSources, openCase } from '@/lib/api/case';
import {
  closeFileHandle,
  getFileChildrenPage,
  getFileMetadata,
  getFileRowsPage,
  getFileTree,
  getTextPreview,
  openFileHandle,
  readFileRange,
} from '@/lib/api/files';
import { importDataSource } from '@/lib/api/imports';
import { getJobsSnapshot } from '@/lib/api/jobs';
import {
  cancelStructureRun,
  getStructureRun,
  listStructureActivities,
  listStructureRunEvents,
  listStructureTargets,
  planStructureRun,
  retryStructureRun,
  startStructureRun,
} from '@/lib/api/structureRuns';
import { startTauriEventBridge, stopTauriEventBridge } from '@/lib/events/tauri-bridge';
import { subscribeToEvent } from '@/lib/events/subscribers';
import type { StructureRunSignal } from '@/types/structureRunSignal';
import { CapabilityKind, CapabilityState } from '@/gen/proto/meow/capability/v1/capability_pb';
import { Goal, ReadPriority } from '@/gen/proto/meow/structure/primitives/v1/primitives_pb';

interface Fixture {
  workspace: string;
  sourcePath: string;
  caseName: string;
  caseRoot: string;
  fileName: string;
  content: string;
}

type RunSummary = Awaited<ReturnType<typeof getStructureRun>>;
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
function check(value: unknown, message: string): asserts value {
  if (!value) throw new Error(message);
}
const retiredInvestigationCommands = [
  'create_notebook_entry',
  'update_notebook_entry',
  'list_notebook_entries',
  'get_notebook_thread',
  'add_evidence_citation',
  'list_investigation_steps',
  'get_ledger_snapshot',
  'seal_ledger_batch',
  'get_ledger_proof',
] as const;

async function checkRetiredInvestigationCommands() {
  for (const command of retiredInvestigationCommands) {
    const error = await invoke(command).then(
      () => undefined,
      (reason: unknown) => reason,
    );
    check(/not found|unknown command/i.test(String(error)), 'Retired IPC command was registered: ' + command);
  }
}

async function finished(caseId: string, runId: string) {
  for (let tries = 0; tries < 80; tries++) {
    const run = await getStructureRun({ caseId, runId });
    if (!['queued', 'running'].includes(run.state)) return run;
    await sleep(250);
  }
  throw new Error('Production run did not settle: ' + runId);
}

async function findFixtureFile(caseId: string, fileName: string) {
  const roots = await getFileTree(caseId);
  const pending = [...roots];
  const seen = new Set<string>();
  while (pending.length && seen.size < 32) {
    const node = pending.shift()!;
    if (seen.has(node.id)) continue;
    seen.add(node.id);
    check(node.evidenceRef, 'Catalog returned an unbound directory');
    const { rows } = await getFileRowsPage(node.evidenceRef);
    const hit = rows.find((row) => row.name === fileName);
    if (hit) return hit;
    if (node.hasChildren) pending.push(...(await getFileChildrenPage(node.evidenceRef)).children);
  }
  throw new Error('Synthetic evidence file not found in the published catalog');
}

function details(error: unknown) {
  if (error instanceof Error) return { message: error.message, stack: error.stack };
  return error;
}

function reportData(value: unknown) {
  return JSON.parse(JSON.stringify(value, (_key, field) => (typeof field === 'bigint' ? field.toString() : field)));
}

export async function accept(fixture: Fixture) {
  const checkpoints: string[] = [];
  const events = new Map<string, Set<string>>();
  const cleanupErrors: unknown[] = [];
  const cancelledJobs = new Set<string>();
  const processingTerminalEvents = new Map<string, number>();
  const runSignals: StructureRunSignal[] = [];
  const topics = [
    'case-opened',
    'case-closed',
    'data-source-imported',
    'structure-run-changed',
    'job-cancelled',
  ] as const;
  const unlisten = topics.map((topic) =>
    subscribeToEvent<{ caseId: string; jobId?: string }>(topic, (event) => {
      const owner = event.payload.caseId;
      const received = events.get(owner) ?? new Set<string>();
      received.add(topic);
      if (topic === 'job-cancelled' && event.payload.jobId) {
        cancelledJobs.add(JSON.stringify([owner, event.payload.jobId]));
      }
      events.set(owner, received);
    }),
  );
  unlisten.push(
    subscribeToEvent<{
      caseId: string;
      dataSourceId: string;
      attemptId: string;
      capability: CapabilityKind;
      state: CapabilityState;
    }>('capability-status-changed', ({ payload }) => {
      if (
        payload.capability !== CapabilityKind.ARTIFACTS ||
        ![CapabilityState.READY, CapabilityState.PARTIAL, CapabilityState.CANCELLED].includes(payload.state)
      )
        return;
      const key = JSON.stringify([payload.caseId, payload.dataSourceId, payload.attemptId]);
      processingTerminalEvents.set(key, (processingTerminalEvents.get(key) ?? 0) + 1);
    }),
  );
  unlisten.push(
    subscribeToEvent<StructureRunSignal>('structure-run-changed', ({ payload }) => {
      runSignals.push(payload);
    }),
  );
  let caseId: string | undefined;
  let handleId: string | undefined;
  let stage = 'initial case';
  let failure: unknown;
  let importedRun: RunSummary | undefined;
  try {
    if (document.readyState === 'loading') {
      await new Promise<void>((resolve) =>
        document.addEventListener('DOMContentLoaded', () => resolve(), { once: true }),
      );
    }
    check(
      document.querySelector('meta[name="meow-ipc-acceptance"][content="isolated"]'),
      'Use a disposable desktop built with the structure IPC acceptance marker',
    );
    check((await getCurrentCase()) === null, 'Use a disposable desktop without an active case');
    await startTauriEventBridge();
    stage = 'create';
    const active = await createCase(fixture.workspace, fixture.caseName);
    caseId = active.id;
    check((await getCurrentCase())?.id === caseId, 'Active case differs from created case');
    await checkRetiredInvestigationCommands();
    checkpoints.push(stage);

    stage = 'import and publish';
    const imported = await importDataSource({
      caseId,
      sourcePath: fixture.sourcePath,
      sourceKind: 'auto',
      platform: 'linux',
      clientRequestKey: 'acceptance-import',
    });
    check(
      imported.caseId === caseId && imported.runId && imported.jobId && imported.attemptId,
      'Import acceptance must carry case, run, job and attempt identities',
    );
    check(!imported.preparationFailure, JSON.stringify(imported.preparationFailure) ?? '');
    importedRun = await finished(caseId, imported.runId);
    check(['succeeded', 'partial'].includes(importedRun.state), 'Synthetic directory import did not publish');
    for (
      let tries = 0;
      tries < 40 && !(await getDataSources(caseId)).some((s) => s.structureRun?.runId === imported.runId);
      tries++
    ) {
      await sleep(250);
    }
    check(
      (await getDataSources(caseId)).some((s) => s.structureRun?.runId === imported.runId),
      'Published source does not reference the accepted import run',
    );
    check(
      (await getJobsSnapshot(caseId)).some((job) => job.id === imported.jobId),
      'Accepted job missing from snapshot',
    );
    checkpoints.push(stage);

    stage = 'catalog and preview';
    const hit = await findFixtureFile(caseId, fixture.fileName);
    check((await getFileMetadata(hit.evidenceRef)).name === fixture.fileName, 'Metadata differs from catalog');
    const opened = await openFileHandle(hit.evidenceRef);
    handleId = opened.handleId;
    const bytes = await readFileRange({
      handleId,
      offset: 0n,
      length: fixture.content.length,
    });
    check(new TextDecoder().decode(bytes.data) === fixture.content, 'Raw evidence bytes differ from fixture');
    check((await getTextPreview(handleId, 256)).content === fixture.content, 'Text preview differs from fixture');
    check(await closeFileHandle(handleId), 'Viewer handle was not closed');
    handleId = undefined;
    checkpoints.push(stage);

    stage = 'plan and replay';
    const pageRequest = {
      caseId,
      runId: imported.runId,
      limit: 32,
      pageBytes: 1048576,
    };
    const activities = await listStructureActivities(pageRequest);
    const capture = activities.entries
      .map((activity) => activity.result?.result)
      .find((result) => result?.case === 'observed' || result?.case === 'frozen')?.value.capture;
    const namespace = activities.entries
      .map((activity) => {
        const plan = activity.plan?.plan;
        const subject = plan?.case === 'standard' ? plan.value.subject?.subject : undefined;
        return subject?.case === 'target' && subject.value.target.case === 'namespace' ? subject.value : undefined;
      })
      .find((selector) => selector !== undefined);
    check(capture && namespace, 'Import activities did not expose a capture and namespace selector');
    const request = {
      clientRequestKey: 'acceptance-plan',
      submission: {
        caseId,
        inputs: [{ input: { case: 'registered' as const, value: capture } }],
        targets: [namespace],
        versionSelection: {
          selection: { case: 'current' as const, value: {} },
        },
        goals: [Goal.NAMESPACE_QUERY],
        resourcePolicy: {
          bytes: 1610612736n,
          readers: 2,
          handles: 64,
          cpu: 1,
          ioDomains: 2,
          priority: ReadPriority.NORMAL,
          activeWorkItems: 64,
          pageRows: 512,
          pageBytes: 1048576n,
        },
      },
    };
    const planned = await planStructureRun(request);
    const replay = await planStructureRun(request);
    check(
      planned.state === 'queued' && replay.runId === planned.runId && replay.attemptId === planned.attemptId,
      'Plan replay must retain the queued run and attempt',
    );
    checkpoints.push(stage);

    stage = 'cancel and retry';
    const run = { caseId, runId: planned.runId };
    const scope = { scope: { case: 'run' as const, value: {} } };
    const job = (await getJobsSnapshot(caseId)).find(
      (item) => item.structureRun?.runId === planned.runId && item.structureRun.attemptId === planned.attemptId,
    );
    check(job, 'Planned run must have a queued Job before cancellation');
    check((await cancelStructureRun({ ...run, scope })).state === 'cancelled', 'Queued cancellation did not settle');
    const expectedCancellation = JSON.stringify([caseId, job.id]);
    for (let tries = 0; tries < 20 && !cancelledJobs.has(expectedCancellation); tries++) await sleep(100);
    check(cancelledJobs.has(expectedCancellation), 'Queued cancellation pushed no event for the settled Job');
    const retried = await retryStructureRun({
      ...run,
      scope,
      clientRequestKey: 'acceptance-retry',
    });
    check(
      retried.runId === planned.runId && retried.attemptId !== planned.attemptId,
      'Retry must retain the run and create a new attempt',
    );
    check((await finished(caseId, retried.runId)).state === 'succeeded', 'Retried registered source did not succeed');
    checkpoints.push(stage);

    stage = 'source processing cancellation';
    const processing = await planStructureRun({
      clientRequestKey: 'acceptance-source-processing',
      submission: {
        ...request.submission,
        targets: [],
        goals: [Goal.ANALYZE],
        analysisProfiles: ['native-artifacts'],
      },
    });
    check(processing.state === 'queued', 'Source processing run unexpectedly started');
    const sourceId = capture.source?.sourceId;
    check(sourceId, 'Source processing run has no captured data source');
    const processingJob = (await getJobsSnapshot(caseId)).find(
      (item) => item.structureRun?.runId === processing.runId && item.structureRun.attemptId === processing.attemptId,
    );
    check(processingJob, 'Source processing run has no bound Job');
    const processingCancel = { caseId, runId: processing.runId, scope };
    const cancelled = await cancelStructureRun(processingCancel);
    const repeated = await cancelStructureRun(processingCancel);
    check(
      [cancelled, repeated].every(
        (result) => result.state === 'cancelled' && result.attemptId === processing.attemptId,
      ),
      'Cancellation changed the processing attempt',
    );
    check(cancelled.eventSequence === repeated.eventSequence, 'Replayed cancellation appended another Run event');
    const terminalRunSignals = () =>
      runSignals.filter(
        (signal) =>
          signal.caseId === caseId &&
          signal.runId === processing.runId &&
          signal.attemptId === processing.attemptId &&
          signal.scope.kind === 'run' &&
          BigInt(signal.sequence) === BigInt(cancelled.eventSequence),
      );
    const terminalKey = JSON.stringify([caseId, sourceId, processing.attemptId]);
    const cancelledKey = JSON.stringify([caseId, processingJob.id]);
    for (
      let tries = 0;
      tries < 20 &&
      (!processingTerminalEvents.has(terminalKey) || !cancelledJobs.has(cancelledKey) || !terminalRunSignals().length);
      tries++
    ) {
      await sleep(100);
    }
    check(
      processingTerminalEvents.get(terminalKey) === 1,
      'Missing or duplicate terminal capability event for the cancelled processing attempt',
    );
    check(cancelledJobs.has(cancelledKey), 'Missing terminal Job event for the cancelled processing attempt');
    check(terminalRunSignals().length === 1, 'Missing or duplicate committed Run signal for the cancelled attempt');
    checkpoints.push(stage);

    stage = 'start and inspect';
    const starting = await planStructureRun({
      ...request,
      clientRequestKey: 'acceptance-start',
    });
    const started = await startStructureRun({ caseId, runId: starting.runId });
    check(
      started.runId === starting.runId && (await finished(caseId, started.runId)).state === 'succeeded',
      'The planned run did not start and succeed',
    );
    const query = { ...pageRequest, runId: started.runId };
    for (const page of [
      await listStructureTargets(query),
      await listStructureActivities(query),
      await listStructureRunEvents(query),
    ]) {
      check(
        page.runId === started.runId && page.attemptId === started.attemptId && page.entries.length > 0,
        'The attempt-bound target, activity or event page was unavailable',
      );
    }
    checkpoints.push(stage);

    stage = 'reopen and event stream';
    await closeCase(caseId);
    check((await getCurrentCase()) === null, 'Close did not clear the active case');
    check((await openCase(fixture.caseRoot)).id === caseId, 'Reopen changed case identity');
    await checkRetiredInvestigationCommands();
    check(
      (await getStructureRun({ caseId, runId: imported.runId })).attemptId === imported.attemptId,
      'Reopen changed the accepted import attempt',
    );
    check(
      (await findFixtureFile(caseId, fixture.fileName)).name === fixture.fileName,
      'Reopen lost published evidence',
    );
    await closeCase(caseId);
    for (let tries = 0; tries < 20 && !topics.every((topic) => events.get(active.id)?.has(topic)); tries++)
      await sleep(100);
    check(
      topics.every((topic) => events.get(active.id)?.has(topic)),
      'Missing real WebView push events: ' + topics.filter((topic) => !events.get(active.id)?.has(topic)),
    );
    checkpoints.push(stage);
  } catch (error) {
    failure = details(error);
  } finally {
    if (handleId) await closeFileHandle(handleId).catch((error) => cleanupErrors.push(details(error)));
    if (caseId) {
      try {
        if ((await getCurrentCase())?.id === caseId) await closeCase(caseId);
      } catch (error) {
        cleanupErrors.push(details(error));
      }
    }
    await stopTauriEventBridge().catch((error) => cleanupErrors.push(details(error)));
    unlisten.forEach((stop) => stop());
  }
  return reportData({
    status: failure || cleanupErrors.length ? 'failed' : 'passed',
    stage,
    error: failure,
    cleanupErrors,
    checkpoints,
    importState: importedRun?.state,
    events: [...(events.get(caseId ?? '') ?? [])],
    workspace: fixture.workspace,
  });
}
