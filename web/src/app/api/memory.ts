/** Read projections for the gateway's memory and graph routes. */
export interface Memory {
  id: string;
  title: string;
  body: string;
  rev: number;
  kind: string;
  scope: string;
  tags: string[];
  status: string;
  evidence: string[];
  author: { principal: string; agent: string; session: string };
  confirmers: number;
  open_disputes: number;
  supersedes: string | null;
  superseded_by: string | null;
  created_at: string;
  updated_at: string;
  score?: number;
}

interface Review {
  rev: number;
  agent: string;
  session: string;
  principal: string;
  evidence: string[];
  created_at: string;
}

export interface RecordHistory {
  memory: Memory;
  confirmations: (Review & { counts: boolean })[];
  disputes: (Review & { reason: string; resolution: string | null; resolved_at: string | null })[];
  revisions: {
    rev: number;
    reason: string;
    kind: string;
    scope: string;
    title: string;
    body: string;
    status: string;
    created_at: string;
    author_agent: string;
    tags: string[];
    evidence: string[];
  }[];
}

export interface GraphNode {
  id: string;
  sort: 'memory' | 'tag' | 'entity' | 'graph' | 'ref';
  label: string;
  depth: number;
  status?: string;
  kind?: string;
  source_file?: string;
  source_location?: string;
}
export interface Edge {
  src: string;
  dst: string;
  relation: string;
  origin: string;
  score: number;
  note?: string;
}
export interface Graph {
  nodes: GraphNode[];
  edges: Edge[];
  truncated?: boolean;
}
export interface Path extends Graph {
  found: boolean;
  exhausted?: boolean;
}
export interface Recall {
  query: string;
  status: string;
  kind: string;
  tag: string;
  scope: string;
}

export interface MemoryEvent {
  seq: number;
  memory_id: string;
  verb: string;
  agent: string;
  rev: number | null;
  summary: string | null;
  created_at: string;
}
