import type { ImportDataSourceResponse } from '@/gen/proto/meow/imports/v1/imports_pb';
import { protobufValue } from './protobuf';
import { runReference } from './source-codec';

export function importAcceptance(response: ImportDataSourceResponse) {
  const reference = runReference(protobufValue(response.result));
  if (!response.jobId) throw new Error('Missing accepted import job identity');
  const failure = response.preparationFailure;
  if (failure && (!failure.code || !failure.message)) throw new Error('Incomplete import preparation failure');
  return {
    ...reference,
    jobId: response.jobId,
    preparationFailure: failure
      ? { code: failure.code, message: failure.message, retryable: failure.retryable }
      : undefined,
  };
}
