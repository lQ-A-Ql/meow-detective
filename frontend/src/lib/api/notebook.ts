import type { MessageInitShape } from '@bufbuild/protobuf';
import {
  CreateEntryRequestSchema,
  EntryListResponseSchema,
  EntryRequestSchema,
  EntryResponseSchema,
  ListEntriesRequestSchema,
  UpdateEntryRequestSchema,
} from '@/gen/proto/meow/notebook/v1/notebook_pb';
import { AddCitationRequestSchema, CitationResponseSchema } from '@/gen/proto/meow/notebook/citations/v1/citations_pb';
import { ListStepsRequestSchema, StepListResponseSchema } from '@/gen/proto/meow/notebook/steps/v1/steps_pb';
import { apiClient } from './client';
import { COMMANDS } from './commands';
import { protobufValue } from './protobuf';

export async function listNotebookEntries(
  request: MessageInitShape<typeof ListEntriesRequestSchema> & { caseId: string },
) {
  const response = await apiClient.requestProto(
    COMMANDS.notebook.LIST_NOTEBOOK_ENTRIES,
    ListEntriesRequestSchema,
    request,
    EntryListResponseSchema,
  );
  return protobufValue(response.result);
}

export async function getNotebookThread(
  request: MessageInitShape<typeof EntryRequestSchema> & { caseId: string; entryId: string },
) {
  const response = await apiClient.requestProto(
    COMMANDS.notebook.GET_NOTEBOOK_THREAD,
    EntryRequestSchema,
    request,
    EntryListResponseSchema,
  );
  return protobufValue(response.result);
}

export async function createNotebookEntry(
  request: MessageInitShape<typeof CreateEntryRequestSchema> & { caseId: string },
) {
  const response = await apiClient.requestProto(
    COMMANDS.notebook.CREATE_NOTEBOOK_ENTRY,
    CreateEntryRequestSchema,
    request,
    EntryResponseSchema,
  );
  return protobufValue(response.result);
}

export async function updateNotebookEntry(
  request: MessageInitShape<typeof UpdateEntryRequestSchema> & { caseId: string },
) {
  const response = await apiClient.requestProto(
    COMMANDS.notebook.UPDATE_NOTEBOOK_ENTRY,
    UpdateEntryRequestSchema,
    request,
    EntryResponseSchema,
  );
  return protobufValue(response.result);
}

export async function addEvidenceCitation(
  request: MessageInitShape<typeof AddCitationRequestSchema> & { caseId: string },
) {
  const response = await apiClient.requestProto(
    COMMANDS.notebook.ADD_EVIDENCE_CITATION,
    AddCitationRequestSchema,
    request,
    CitationResponseSchema,
  );
  return protobufValue(response.result);
}

export async function listInvestigationSteps(
  request: MessageInitShape<typeof ListStepsRequestSchema> & { caseId: string },
) {
  const response = await apiClient.requestProto(
    COMMANDS.notebook.LIST_INVESTIGATION_STEPS,
    ListStepsRequestSchema,
    request,
    StepListResponseSchema,
  );
  return protobufValue(response.result);
}
