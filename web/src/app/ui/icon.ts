import { Component, input } from '@angular/core';

const shapes = {
  flag: 'M5 21V4Q9 2 13 4T21 4V14Q17 16 13 14T5 14',
  check: 'M3 12l6 6L21 5',
  columns: 'M3 4h18v16H3ZM9 4v16M15 4v16',
  flow: 'M3 5C13 5 11 19 21 19M3 19C13 19 11 5 21 5M3 12h18',
  tag: 'M3 3h9l9 9-9 9-9-9ZM8 8h.1',
  file: 'M5 3h9l5 5v13H5ZM14 3v6h5M9 13h6m-6 4h4',
  code: 'M7 6l-5 6 5 6M17 6l5 6-5 6M14 4l-4 16',
  bars: 'M4 20V9m5 11V4m6 16v-7m5 7V7',
  filter: 'M3 5h18l-7 8v5l-4 2v-7Z',
  pin: 'M9 3h6v6l4 4v2H5v-2l4-4ZM12 15v6',
  download: 'M12 3v12m-5-5 5 5 5-5M4 16v5h16v-5',
  save: 'M5 3h14v18l-7-5-7 5Z',
  history: 'M3 12a9 9 0 1 0 3-7L3 8m0-5v5h5m4-1v6l3 2',
  graph:
    'M9 5a3 3 0 1 0 6 0 3 3 0 0 0-6 0ZM2 18a3 3 0 1 0 6 0 3 3 0 0 0-6 0Zm14 0a3 3 0 1 0 6 0 3 3 0 0 0-6 0ZM6 15l5-7m2 0 5 7M8 18h8',
  sound: 'M3 9h4l5-4v14l-5-4H3ZM16 8a6 6 0 0 1 0 8m3-11a10 10 0 0 1 0 14',
  mute: 'M3 9h4l5-4v14l-5-4H3ZM16 10l5 5m0-5-5 5',
  expand: 'M3 9V3h6m6 0h6v6M3 15v6h6m6 0h6v-6',
  shrink: 'M9 3v6H3m12-6v6h6M3 15h6v6m6 0v-6h6',
  pause: 'M8 5v14m8-14v14',
  play: 'M6 4.9a1 1 0 0 1 1.53-.85L20 11.14a1 1 0 0 1 0 1.72L7.53 20A1 1 0 0 1 6 19.1Z',
  back: 'M21 12H4m7-7-7 7 7 7',
  arrow: 'M3 12h17m-7-7 7 7-7 7',
  mail: 'M3 5h18v14H3ZM3 6l9 7 9-7',
  lock: 'M5 10h14v11H5ZM8 10V7a4 4 0 0 1 8 0v3m-4 4v3',
  eye: 'M2 12Q12-3 22 12 12 27 2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0',
  closed: 'M3 3l18 18M6 7q-2 2-4 5 5 8 13 7M10 5q7-1 12 7l-3 4',
  plus: 'M12 4v16M4 12h16',
  list: 'M4 6h16M4 12h16M4 18h16',
  database:
    'M4 6a8 3.5 0 1 0 16 0 8 3.5 0 1 0-16 0Zm0 0v12c0 4.5 16 4.5 16 0V6M4 12c0 4.5 16 4.5 16 0',
  key: 'M14 14a6 6 0 1 0-4-4L3 17v4h4v-3h3Zm2-6h.25',
  orbit: 'M14 12a2 2 0 1 0-4 0 2 2 0 1 0 4 0ZM2 17a11 5 -28 1 0 20-10A11 5 -28 1 0 2 17Z',
  search: 'M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0Zm-2 5 6 6',
  refresh: 'M20 10a8 8 0 1 0-1 7M20 4v6h-6',
  close: 'M5 5l14 14M5 19 19 5',
  copy: 'M8 8h12v13H8ZM4 16V3h11',
};

@Component({
  selector: 'app-icon',
  host: { 'aria-hidden': 'true' },
  template:
    '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path [attr.d]="shapes[name()]" /></svg>',
  styles: ':host, svg { display: block; width: 1em; height: 1em; flex: none; }',
})
export class Icon {
  readonly shapes = shapes;
  readonly name = input.required<keyof typeof shapes>();
}
