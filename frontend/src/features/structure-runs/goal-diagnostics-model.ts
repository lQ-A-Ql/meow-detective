import type { TFunction } from 'i18next';
import type { StructureGoalSupport } from '@/types/structureGoal';
import { isApiErrorDto } from '@/lib/errors';
import { goalDiagnosticText } from './goal-diagnostic-text';
import { GoalEventPageError, type GoalMetadataEntry } from './goal-event-page';

export interface GoalDiagnosticRow {
  key: string;
  consumer: string;
  goal: string;
  profile?: string;
  status: string;
  incomplete: boolean;
  diagnostic?: string;
}

const goals = [
  'inventory',
  'namespace_query',
  'range_read',
  'export',
  'analyze',
  'event_query',
  'historical_query',
  'deep_verify',
  'runtime_inspection',
];
const profiles = [
  'native-import',
  'native-artifacts',
  'native-timeline',
  'ceph-osd-metadata',
  'cephfs-namespace',
  'kubernetes-metadata',
  'guest-linux-artifacts',
];
const statuses = [
  'verified',
  'partial',
  'needs_evidence',
  'unsupported_feature',
  'corrupt_metadata',
  'conflicted',
  'failed',
  'cancelled',
];

export function goalDiagnosticRows(entries: GoalMetadataEntry[], t: TFunction): GoalDiagnosticRow[] {
  const consumers = new Map<string, number>();
  return entries
    .map(({ key, metadata }) => {
      if (
        !goals.includes(metadata.goal) ||
        !statuses.includes(metadata.status) ||
        (metadata.profileId !== undefined && !profiles.includes(metadata.profileId)) ||
        (metadata.status === 'verified') !== (metadata.diagnostic === undefined) ||
        (metadata.status === 'verified') !== (metadata.error === undefined)
      ) {
        throw new GoalEventPageError('invalid_page');
      }
      if (!consumers.has(metadata.consumerId)) consumers.set(metadata.consumerId, consumers.size + 1);
      return {
        key,
        consumer: t('structureRun.diagnostics.consumer', { number: consumers.get(metadata.consumerId) }),
        goal: t(`structureRun.diagnostics.goals.${metadata.goal}`),
        profile:
          metadata.profileId === undefined ? undefined : t(`structureRun.diagnostics.profiles.${metadata.profileId}`),
        status: t(`structureRun.outcomes.${metadata.status}`),
        incomplete: metadata.status !== 'verified',
        diagnostic: metadata.diagnostic ? goalDiagnosticText(metadata.diagnostic, t) : undefined,
      };
    })
    .sort((left, right) => (left.incomplete ? 0 : 1) - (right.incomplete ? 0 : 1));
}

function reference(value: string, prefixes: string[]): string {
  if (
    !prefixes.some(
      (prefix) =>
        value.startsWith(prefix) &&
        value.length === prefix.length + 64 &&
        /^[0-9a-f]{64}$/.test(value.slice(prefix.length)),
    )
  ) {
    throw new GoalEventPageError('invalid_page');
  }
  return value;
}

export function goalSupportRows(entries: StructureGoalSupport[]) {
  return entries.map((support) => ({
    workKey: reference(support.workKey, ['structure-work-v1-']),
    evidenceId:
      support.evidenceId === undefined
        ? undefined
        : /^snapshot-analysis-receipt-v2-[0-9a-f]{64}-[0-9a-f]{64}$/.test(support.evidenceId)
          ? support.evidenceId
          : reference(support.evidenceId, [
              '',
              'structure-bootstrap-receipt-v1-',
              'structure-bootstrap-observation-receipt-v1-',
            ]),
  }));
}

export function goalQueryErrorText(error: unknown, t: TFunction): string | undefined {
  if (!error) return undefined;
  const expired =
    (error instanceof GoalEventPageError && error.reason === 'snapshot_changed') ||
    (isApiErrorDto(error) &&
      ['STRUCTURE_QUERY_INVALID_CURSOR', 'STRUCTURE_QUERY_SNAPSHOT_CHANGED'].includes(error.code));
  return t(`structureRun.diagnostics.${expired ? 'expired' : 'queryFailed'}`);
}
