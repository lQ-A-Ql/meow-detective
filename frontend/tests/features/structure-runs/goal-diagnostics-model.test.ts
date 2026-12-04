import { describe, expect, it } from 'vitest';
import i18n from '@/i18n';
import type { StructureGoalDiagnostic } from '@/types/structureGoal';
import { goalDiagnosticText } from '@/features/structure-runs/goal-diagnostic-text';
import {
  goalDiagnosticRows,
  goalQueryErrorText,
  goalSupportRows,
} from '@/features/structure-runs/goal-diagnostics-model';
import { GoalEventPageError } from '@/features/structure-runs/goal-event-page';
import {
  goalEntry,
  goalReceipt,
  goalWorkKey,
  missingAnalysisGoal,
  verifiedRangeGoal,
} from '../../fixtures/structure-goal-diagnostics';

const t = i18n.getFixedT('en');

describe('saved goal diagnostic projection', () => {
  it('shows an analysis gap independently from a verified range for the same subject', () => {
    const rows = goalDiagnosticRows([goalEntry(verifiedRangeGoal), goalEntry(missingAnalysisGoal)], t);
    expect(rows[0]).toMatchObject({
      consumer: 'Subject 1',
      goal: 'Analysis',
      profile: 'Native artifact analysis',
      status: 'More evidence required',
      incomplete: true,
      diagnostic: 'Required processor is unavailable: Native artifact processor',
    });
    expect(rows[1]).toMatchObject({ consumer: 'Subject 1', goal: 'Range read', status: 'Verified', incomplete: false });
    expect(rows[1].diagnostic).toBeUndefined();
  });

  it('keeps resource values exact while the original error JSON remains opaque', () => {
    const errorJson = '{"message":"C:\\\\private\\\\evidence.raw token=private-secret"}';
    const metadata = {
      ...missingAnalysisGoal,
      consumerId: 'C:\\private\\consumer-secret',
      errorJson,
      status: 'failed' as const,
      diagnostic: {
        kind: 'target' as const,
        failure: {
          kind: 'resource_limit' as const,
          resource: 'bytes' as const,
          required: '18446744073709551615',
          limit: '9007199254740993',
        },
      },
    };
    const rows = goalDiagnosticRows([goalEntry(metadata)], t);
    expect(rows[0].diagnostic).toBe('Byte budget exceeded: required 18446744073709551615, limit 9007199254740993');
    const displayed = rows.map(({ key: _key, ...display }) => display);
    expect(JSON.stringify(displayed)).not.toContain('private-secret');
    expect(JSON.stringify(displayed)).not.toContain('private');
    expect(metadata.errorJson).toBe(errorJson);
  });

  it('projects each closed failure kind using centralized copy in both languages', () => {
    const diagnostics: StructureGoalDiagnostic[] = [
      { kind: 'missing_producer', producerId: 'native-processing/process-artifacts' },
      { kind: 'unsupported_platform', platform: 'android' },
      { kind: 'unsupported_scope' },
      { kind: 'unsupported_goal' },
      { kind: 'incomplete_output' },
      { kind: 'target', failure: { kind: 'missing_capabilities', capabilities: ['block_range', 'namespace'] } },
      { kind: 'target', failure: { kind: 'missing_evidence', requirement: 'native_version_witness' } },
      { kind: 'target', failure: { kind: 'unsupported_feature', capability: 'runtime_state' } },
      { kind: 'target', failure: { kind: 'corrupt_metadata', reason: 'truncated' } },
      { kind: 'target', failure: { kind: 'conflicted', reason: 'input_changed' } },
      { kind: 'target', failure: { kind: 'cancelled', scope: 'target' } },
      { kind: 'target', failure: { kind: 'resource_limit', resource: 'cpu', required: '4', limit: '1' } },
      {
        kind: 'target',
        failure: { kind: 'resource_limit', resource: 'mapping_nodes', required: '4097', limit: '4096' },
      },
      {
        kind: 'target',
        failure: {
          kind: 'resource_limit',
          resource: 'read_operations',
          required: '18446744073709551615',
          limit: '4096',
        },
      },
      {
        kind: 'target',
        failure: { kind: 'resource_limit', resource: 'dependency_edges', required: '4097', limit: '4096' },
      },
      { kind: 'target', failure: { kind: 'io_unavailable' } },
      { kind: 'target', failure: { kind: 'deadline_exceeded' } },
      { kind: 'target', failure: { kind: 'required_dependency_failed' } },
    ];
    for (const language of ['en', 'zh-CN']) {
      for (const diagnostic of diagnostics) {
        const text = goalDiagnosticText(diagnostic, i18n.getFixedT(language));
        expect(text.length).toBeGreaterThan(0);
        expect(text).not.toContain('structureRun.');
      }
    }
  });

  it('rejects a missing diagnostic, unrecognized enum and unsafe support identity', () => {
    expect(() => goalDiagnosticRows([goalEntry({ ...missingAnalysisGoal, diagnostic: undefined })], t)).toThrow();
    expect(() =>
      goalDiagnosticText(
        {
          kind: 'missing_producer',
          producerId: 'C:\\private\\secret',
        } as unknown as StructureGoalDiagnostic,
        t,
      ),
    ).toThrow();
    expect(() =>
      goalSupportRows([{ consumerId: 'consumer', goal: 'range_read', workKey: 'C:\\private\\secret' }]),
    ).toThrow();
    expect(
      goalSupportRows([{ consumerId: 'consumer', goal: 'range_read', workKey: goalWorkKey, evidenceId: goalReceipt }]),
    ).toEqual([{ workKey: goalWorkKey, evidenceId: goalReceipt }]);
  });

  it('uses safe query error copy without displaying backend details or arbitrary messages', () => {
    const error = {
      code: 'STRUCTURE_QUERY_INVALID_CURSOR',
      category: 'security',
      message: 'C:\\private\\secret token=hidden',
      details: { path: 'C:\\private\\source', secret: 'hidden' },
    };
    expect(goalQueryErrorText(error, t)).toBe('This diagnostic page has expired. Reload the saved results.');
    expect(goalQueryErrorText(new GoalEventPageError('snapshot_changed'), t)).toBe(goalQueryErrorText(error, t));
    expect(goalQueryErrorText(new Error('secret'), t)).toBe('The saved diagnostics could not be read');
  });
});
