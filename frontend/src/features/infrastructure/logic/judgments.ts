export type Relation = { sourceId: string; targetId: string; role: string };

export function sameRelation(left?: Relation, right?: Relation) {
  return (
    !!left &&
    !!right &&
    left.sourceId === right.sourceId &&
    left.targetId === right.targetId &&
    left.role === right.role
  );
}

export function judgmentPeriod(from: string, until: string) {
  const start = from ? Math.floor(Date.parse(`${from}Z`) / 1000) : undefined;
  const end = until ? Math.floor(Date.parse(`${until}Z`) / 1000) : undefined;
  if (start !== undefined && !Number.isFinite(start)) return undefined;
  if (end !== undefined && !Number.isFinite(end)) return undefined;
  if (start !== undefined && end !== undefined && start >= end) return undefined;
  return {
    validFrom: start === undefined ? undefined : BigInt(start),
    validUntil: end === undefined ? undefined : BigInt(end),
  };
}

export function periodInput(value?: bigint) {
  return judgmentTime(value)?.replace(/\.000Z$/, '') ?? '';
}

export function judgmentTime(value?: bigint) {
  if (value === undefined) return undefined;
  const time = new Date(Number(value) * 1000);
  return Number.isFinite(time.getTime()) ? time.toISOString() : value.toString();
}
