import type { TFunction } from 'i18next';

export function kindLabel(kind: string, t: TFunction) {
  return translatedOrHumanized(`infrastructure.kinds.${kind}`, kind, t);
}

export function relationLabel(relation: string, t: TFunction) {
  return translatedOrHumanized(`infrastructure.relations.${relation}`, relation, t);
}

export function stateLabel(value: string, t: TFunction) {
  return translatedOrHumanized(`infrastructure.states.${value}`, value, t);
}

function translatedOrHumanized(key: string, value: string, t: TFunction) {
  const translated = t(key);
  return translated === key ? humanize(value) : translated;
}

function humanize(value: string) {
  return value.replace(/_/g, ' ').replace(/\b\w/g, (letter: string) => letter.toUpperCase());
}
