import { relationLabel, nodeLabel } from './language';
import { Component, computed, inject, input, linkedSignal, output, signal } from '@angular/core';
import { Graph, GraphNode } from '../../../api/memory';
import { GameSettings } from '../../../ui/game-controls';
import { Icon } from '../../../ui/icon';

const palette = {
  memory: '#c2ff49',
  tag: '#c3a2ff',
  entity: '#ffbd75',
  graph: '#ff9db2',
  ref: '#80d9ff',
};

export function neighbors(graph: Graph) {
  const source = graph.nodes[0];
  if (!source) return [];
  const byId = new Map(graph.nodes.map((n) => [n.id, n]));
  return graph.edges.flatMap((edge) => {
    const outgoing = source.id === edge.src;
    if (!outgoing && source.id !== edge.dst) return [];
    const node = byId.get(outgoing ? edge.dst : edge.src);
    if (!node || node === source) return [];
    return [{ node, edge, outgoing, color: palette[node.sort] }];
  });
}

@Component({
  selector: 'app-constellation',
  imports: [Icon],
  templateUrl: './constellation.html',
  styleUrl: './constellation.css',
  host: { '[class.still]': 'game.paused()' },
})
export class Constellation {
  readonly game = inject(GameSettings);
  readonly graph = input.required<Graph>();
  readonly picked = output<string>();
  readonly center = computed(() => this.graph().nodes[0]);
  readonly palette = palette;
  readonly relationLabel = relationLabel;
  readonly nodeLabel = nodeLabel;
  readonly links = computed(() => neighbors(this.graph()));
  readonly kind = linkedSignal(() => {
    this.graph();
    return '';
  });
  readonly kinds = computed(() => [...new Set(this.links().map((link) => link.node.sort))]);
  readonly matching = computed(() =>
    this.links().filter((l) => !this.kind() || this.kind() === l.node.sort),
  );
  readonly page = linkedSignal(() => {
    this.matching();
    return 0;
  });
  readonly hover = signal<number | null>(null);
  readonly list = signal(false);
  readonly stars = Array.from({ length: 160 }, (_, i) => ({
    x: (i * 59.637) % 100,
    y: (i * i * 3.788) % 100,
    r: i % 7 ? 0.65 : 1.3,
  }));
  readonly rings = Array.from({ length: 20 }, (_, i) => i * 9);
  readonly visible = computed(() => {
    const slice = this.matching().slice(this.page() * 6, this.page() * 6 + 6);
    return slice.map((link, i) => {
      const n = slice.length;
      const a = (2 * Math.PI * i) / n + (n === 4 ? Math.PI / 4 : n === 2 ? 0 : -Math.PI / 2);
      const x = 50 + (n === 4 ? 38 : 33) * Math.cos(a);
      const y = 50 + (n === 4 ? 42 : 36) * Math.sin(a);
      const curve =
        ' Q ' + ((50 + x) / 2 - 0.18 * (y - 50)) + ' ' + ((50 + y) / 2 + 0.18 * (x - 50)) + ' ';
      const point = x + ' ' + y;
      const path = link.outgoing ? 'M50 50' + curve + point : 'M' + point + curve + '50 50';
      return { ...link, x, y, path };
    });
  });
  readonly preview = computed(() => this.visible()[this.hover() ?? -1]);
  icon(node: GraphNode) {
    return ({ memory: 'orbit', tag: 'tag', ref: 'file', entity: 'graph', graph: 'code' } as const)[
      node.sort
    ];
  }
}
