import { Edge, GraphNode } from '../../../api/memory';

const states: Record<string, string> = {
  inferred: 'Unverified',
  confirmed: 'Confirmed',
  disputed: 'Disputed',
  superseded: 'Replaced',
  forgotten: 'Forgotten',
};
export function statusLabel(status: string) {
  return Object.hasOwn(states, status) ? states[status] : status;
}

export function scopeLabel(scope: string) {
  if (scope === 'global') return 'All projects';
  return scope.replace(/^project:(?:github\.com\/)?/, '').replace(/^(client|org|run):/, '$1 · ');
}

export function nodeLabel(sort: GraphNode['sort']) {
  return { ref: 'Source', graph: 'Code', entity: 'Topic', memory: 'Memory', tag: 'Tag' }[sort];
}

// Phrasing is relative to the selected memory. Keep user-defined relations
// and direction available even when we don't know the inverse verb.
const relations: Record<string, [string, string]> = {
  caused_by: ['Caused by', 'Led to'],
  depends_on: ['Depends on', 'Needed for'],
  elaborates: ['Expands on', 'More detail'],
  contradicts: ['Contradicts', 'Contradicted by'],
  example_of: ['Example of', 'Example'],
  same_topic: ['Same topic', 'Same topic'],
  supersedes: ['Replaces', 'Replaced by'],
  mentions: ['Mentions', 'Mentioned by'],
  cites: ['Source', 'Cited by'],
  tagged: ['Tag', 'Tagged memory'],
  locates: ['Code', 'Referenced by'],
};
export function relationLabel(edge: Edge, outgoing: boolean) {
  if (Object.hasOwn(relations, edge.relation)) return relations[edge.relation][outgoing ? 0 : 1];
  return (outgoing ? '→ ' : '← ') + edge.relation.replaceAll('_', ' ');
}
