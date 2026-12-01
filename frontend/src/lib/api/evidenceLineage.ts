import type { EvidenceLineagePage, EvidenceLineageRequest } from '@/types/evidenceLineage';
import { apiClient } from './client';
import { COMMANDS } from './commands';

export function getEvidenceLineage(request: EvidenceLineageRequest): Promise<EvidenceLineagePage> {
  return apiClient.request<EvidenceLineagePage>(COMMANDS.evidenceLineage.GET, { request });
}
