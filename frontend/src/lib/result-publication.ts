import { ResultPublicationState, type ResultOrigin } from '@/gen/proto/meow/common/v1/result_pb';

export function selectedResultPublication(origin: ResultOrigin | undefined): 'confirmed' | 'unconfirmed' | undefined {
  if (!origin) return undefined;
  switch (origin.publication) {
    case ResultPublicationState.CONFIRMED:
      return 'confirmed';
    case ResultPublicationState.UNCONFIRMED:
      return 'unconfirmed';
    default:
      throw new Error('Result publication state is invalid');
  }
}
