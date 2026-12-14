import { useCallback, useEffect, useMemo } from 'react';
import { selectedResultPublication } from '@/lib/result-publication';
import { sameEvidenceReference } from '@/lib/evidence-reference';
import {
  useArtifactById,
  useArtifactFamilies,
  useArtifactFamilyCounts,
  useInfiniteArtifactRows,
} from '@/features/artifacts/hooks';
import { useArtifactsSelectionModel } from '@/features/artifacts/use-artifacts-page-model';
import { useCapabilityMatrix, useRetrySourceCapability } from '@/features/capability/hooks';
import { selectCapabilityProgressRows } from '@/features/capability/capability-progress-model';
import { CapabilityKind } from '@/types/models';
import { useDataSources } from '@/lib/query/case-session';
import { errorMessage } from '@/lib/errors';
import type { ArtifactRow } from '@/types/models';

/** Owns artifact queries, persisted selection state, and cross-workspace navigation. */
export function useArtifactsWorkspaceModel() {
  const {
    openArtifactSource,
    openArtifactTimeline,
    selectedArtifactFamily,
    setSelectedArtifactFamily,
    selectedArtifactReference,
    selectArtifact,
  } = useArtifactsSelectionModel();
  const artifactFamilies = useArtifactFamilies();
  const artifactFamilyCounts = useArtifactFamilyCounts();
  const artifactRowsQuery = useInfiniteArtifactRows(selectedArtifactFamily);
  const rows = useMemo(
    () => (artifactRowsQuery.data?.pages ?? []).flatMap((page) => page?.items ?? []),
    [artifactRowsQuery.data],
  );
  const totalRows = artifactRowsQuery.data?.pages[0]?.total ?? 0;
  const selectedArtifactQuery = useArtifactById(selectedArtifactReference);
  const { data: dataSources } = useDataSources();

  useEffect(() => {
    const selectedArtifact = selectedArtifactQuery.data;
    if (selectedArtifact?.artifactType && selectedArtifact.artifactType !== selectedArtifactFamily) {
      setSelectedArtifactFamily(selectedArtifact.artifactType);
    }
  }, [selectedArtifactFamily, selectedArtifactQuery.data, setSelectedArtifactFamily]);

  const tableRows = useMemo(() => {
    if (
      !selectedArtifactQuery.data ||
      rows.some((row) => sameEvidenceReference(row.evidenceRef, selectedArtifactQuery.data!.evidenceRef))
    ) {
      return rows;
    }
    return [selectedArtifactQuery.data, ...rows];
  }, [rows, selectedArtifactQuery.data]);
  const selectedArtifact = selectedArtifactReference
    ? (selectedArtifactQuery.data ??
      tableRows.find((row) => sameEvidenceReference(row.evidenceRef, selectedArtifactReference)))
    : tableRows[0];
  const { data: capabilityMatrix } = useCapabilityMatrix();
  const capabilityRetry = useRetrySourceCapability();
  const artifactsCapabilities = useMemo(
    () => selectCapabilityProgressRows(capabilityMatrix, CapabilityKind.ARTIFACTS),
    [capabilityMatrix],
  );
  const retryArtifactsCapability = useCallback(
    (dataSourceId: string) => {
      if (capabilityRetry.isPending) return;
      capabilityRetry.mutate({ dataSourceId, capability: CapabilityKind.ARTIFACTS });
    },
    [capabilityRetry],
  );
  const retryErrors = useMemo(() => {
    const errors = new Map<string, string>();
    if (capabilityRetry.error && capabilityRetry.variables?.dataSourceId) {
      errors.set(capabilityRetry.variables.dataSourceId, errorMessage(capabilityRetry.error));
    }
    return errors;
  }, [capabilityRetry.error, capabilityRetry.variables?.dataSourceId]);
  const systemdStateCounts = useMemo(() => {
    if (selectedArtifactFamily !== 'LinuxSystemConfig') return undefined;
    return tableRows.reduce<Record<string, number>>((counts, row) => {
      if (row.attrs.configKind === 'systemdServiceUnit') {
        const state = String(row.attrs.state ?? 'unknown');
        counts[state] = (counts[state] ?? 0) + 1;
      }
      return counts;
    }, {});
  }, [selectedArtifactFamily, tableRows]);
  const families = useMemo(() => {
    const counts = new Map(artifactFamilyCounts.data?.map((entry) => [entry.family, entry.count]));
    return (artifactFamilies.data ?? []).map((family) => ({
      family,
      count: counts.get(family) ?? tableRows.length,
    }));
  }, [artifactFamilies.data, artifactFamilyCounts.data, tableRows.length]);
  const onArtifactRowClick = useCallback(
    (artifact: ArtifactRow) => selectArtifact(artifact.evidenceRef),
    [selectArtifact],
  );
  const loadNextPage = useCallback(() => {
    void artifactRowsQuery.fetchNextPage();
  }, [artifactRowsQuery]);
  const retry = useCallback(() => {
    void artifactRowsQuery.refetch();
  }, [artifactRowsQuery]);

  return {
    families,
    hasMore: artifactRowsQuery.hasNextPage,
    initialLoadFailed: artifactRowsQuery.isError && rows.length === 0,
    loadContextKey: selectedArtifactFamily,
    loadMoreFailed: artifactRowsQuery.isFetchNextPageError,
    loadNextPage,
    loadStateKey: artifactRowsQuery.dataUpdatedAt,
    loadingMore: artifactRowsQuery.isFetchingNextPage,
    onArtifactRowClick,
    openArtifactSource,
    openArtifactTimeline,
    retry,
    selectedArtifact,
    selectedResultPublication: selectedResultPublication(selectedArtifact?.origin),
    selectedArtifactFamily,
    selectArtifactFamily: setSelectedArtifactFamily,
    tableRows,
    totalRows,
    artifactsCapabilities,
    dataSources: dataSources ?? [],
    retryArtifactsCapability,
    retryingArtifactsSourceId: capabilityRetry.isPending ? capabilityRetry.variables?.dataSourceId : undefined,
    artifactsRetryErrors: retryErrors,
    systemdStateCounts,
  };
}

export type ArtifactsWorkspaceModel = ReturnType<typeof useArtifactsWorkspaceModel>;
