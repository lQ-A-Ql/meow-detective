import type { TFunction } from 'i18next';

export function kindLabel(kind: string, t: TFunction) {
  return translatedOrHumanized(`infrastructure.kinds.${kind}`, kind, t);
}

export function relationLabel(relation: string, t: TFunction) {
  return translatedOrHumanized(`infrastructure.relations.${relation}`, relation, t);
}

export function storageRoleLabel(role: string, t: TFunction) {
  if (role.startsWith('lv:')) return t('storageWorkspace.roles.lv', { id: role.slice(3) });
  return translatedOrHumanized(`storageWorkspace.roles.${role}`, role, t);
}

export function stateLabel(value: string, t: TFunction) {
  return translatedOrHumanized(`infrastructure.states.${value}`, value, t);
}

export function faultLabel(status: string) {
  if (status === 'DEGRADED') return 'degraded';
  if (status === 'VERIFIED') return 'verified';
  return 'unproven';
}

function translatedOrHumanized(key: string, value: string, t: TFunction) {
  const translated = t(key);
  return translated === key ? humanize(value) : translated;
}

function humanize(value: string) {
  return value.replace(/_/g, ' ').replace(/\b\w/g, (letter: string) => letter.toUpperCase());
}
