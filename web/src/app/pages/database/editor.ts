import {
  AfterViewInit,
  Component,
  ElementRef,
  OnDestroy,
  effect,
  inject,
  input,
  output,
  signal,
} from '@angular/core';
import {
  autocompletion,
  completionKeymap,
  startCompletion,
  closeBrackets,
  closeBracketsKeymap,
} from '@codemirror/autocomplete';
import { defaultKeymap, history, historyField, historyKeymap } from '@codemirror/commands';
import { SQLite, sql } from '@codemirror/lang-sql';
import { bracketMatching, syntaxHighlighting, HighlightStyle } from '@codemirror/language';
import { searchKeymap, highlightSelectionMatches, openSearchPanel } from '@codemirror/search';
import { Compartment, EditorState } from '@codemirror/state';
import {
  EditorView,
  keymap,
  lineNumbers,
  highlightActiveLine,
  highlightActiveLineGutter,
  placeholder,
} from '@codemirror/view';
import { tags } from '@lezer/highlight';
import { Schema } from '../../api/memoire';

const theme = EditorView.theme(
  {
    '&': { backgroundColor: 'var(--sunken)', color: '#ebf3e5', height: '100%', fontSize: '12px' },
    '&.cm-focused': { outline: 'none', boxShadow: 'inset 3px 0 var(--accent)' },
    '.cm-scroller': { fontFamily: 'var(--mono)', lineHeight: '1.85', overflow: 'auto' },
    '.cm-content': { padding: '12px 0', caretColor: 'var(--accent)' },
    '.cm-line': { padding: '0 14px' },
    '.cm-gutters': {
      background: 'transparent',
      color: '#808b81',
      borderRight: '1px solid var(--rule)',
    },
    '.cm-lineNumbers .cm-gutterElement': { padding: '0 12px' },
    '.cm-activeLine, .cm-activeLineGutter': { backgroundColor: '#baff3908' },
    '.cm-tooltip,.cm-panels': {
      background: 'var(--surface-2)',
      color: 'var(--ink)',
      borderColor: 'var(--rule)',
    },
    '.cm-tooltip-autocomplete ul li[aria-selected]': {
      background: 'var(--accent-soft)',
      color: 'var(--accent)',
    },
    '.cm-placeholder': { color: 'var(--ink-3)' },
    '.cm-search input': { width: '10em', height: '26px', padding: '2px 6px', fontSize: '12px' },
    '.cm-search': { fontSize: '12px' },
    '.cm-button': { background: 'var(--rule)', color: 'var(--ink)', border: 'none' },
  },
  { dark: true },
);

const colors = HighlightStyle.define([
  { tag: tags.keyword, color: '#c2ff49' },
  { tag: [tags.string, tags.special(tags.string)], color: '#ffcb8b' },
  { tag: [tags.number, tags.bool, tags.null], color: '#88dfff' },
  { tag: tags.operator, color: '#c5a5ff' },
  { tag: tags.comment, color: '#95a696', fontStyle: 'italic' },
]);

function dialect(schema: Schema | null) {
  const tables = schema ? [...schema.tables, ...schema.views] : [];
  return sql({
    dialect: SQLite,
    upperCaseKeywords: true,
    schema: Object.fromEntries(tables.map((t) => [t.name, t.columns.map((c) => c.name)])),
  });
}

// Keep undo and selection in memory without retaining a detached view or its listeners.
export interface EditorSession {
  snapshot?: unknown;
  scrollTop?: number;
  height?: string;
}

@Component({
  selector: 'app-editor',
  template: '',
  styles:
    ':host {display:block;min-width:0;height:150px;min-height:100px;max-height:70vh;resize:vertical;overflow:auto}',
})
export class Editor implements AfterViewInit, OnDestroy {
  readonly initial = input.required<string>();
  readonly session = input.required<EditorSession>();
  readonly schema = input.required<Schema | null>();
  readonly changed = output<string>();
  readonly run = output<void>();
  readonly selected = signal(false);
  private readonly element = inject(ElementRef<HTMLElement>);
  private readonly language = new Compartment();
  private view?: EditorView;
  constructor() {
    effect(() => {
      const schema = this.schema();
      this.view?.dispatch({ effects: this.language.reconfigure(dialect(schema)) });
    });
  }
  ngAfterViewInit() {
    const execute = () => {
      this.run.emit();
      return true;
    };
    const config = {
      doc: this.initial(),
      extensions: [
        this.language.of(dialect(this.schema())),
        theme,
        syntaxHighlighting(colors),
        EditorView.contentAttributes.of({
          'aria-label': 'SQL',
          spellcheck: 'false',
          autocapitalize: 'off',
        }),
        placeholder('SELECT * FROM sqlite_schema;'),
        EditorState.tabSize.of(2),
        lineNumbers(),
        highlightActiveLine(),
        highlightActiveLineGutter(),
        history(),
        bracketMatching(),
        closeBrackets(),
        autocompletion(),
        highlightSelectionMatches(),
        EditorView.lineWrapping,
        keymap.of([
          { key: 'Mod-Enter', run: execute },
          { key: 'Ctrl-Enter', run: execute },
          ...completionKeymap,
          ...closeBracketsKeymap,
          ...searchKeymap,
          ...defaultKeymap,
          ...historyKeymap,
        ]),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) this.changed.emit(update.state.doc.toString());
          this.selected.set(!update.state.selection.main.empty);
        }),
      ],
    };
    const session = this.session();
    const parent = this.element.nativeElement;
    if (session.height) parent.style.height = session.height;
    const state = session.snapshot
      ? EditorState.fromJSON(session.snapshot, config, { historyField })
      : EditorState.create(config);
    this.view = new EditorView({ parent, state });
    this.selected.set(!state.selection.main.empty);
    if (session.scrollTop) this.view.scrollDOM.scrollTop = session.scrollTop;
    session.snapshot = undefined;
  }
  ngOnDestroy() {
    if (!this.view) return;
    const session = this.session();
    session.snapshot = this.view.state.toJSON({ historyField });
    session.scrollTop = this.view.scrollDOM.scrollTop;
    session.height = this.element.nativeElement.style.height;
    this.view.destroy();
    this.view = undefined;
  }
  selection() {
    const state = this.view?.state;
    return state ? state.sliceDoc(state.selection.main.from, state.selection.main.to) : '';
  }
  replace(text: string) {
    const view = this.view;
    if (!view) return;
    view.dispatch({
      changes: { from: 0, to: view.state.doc.length, insert: text },
      selection: { anchor: text.length },
    });
    view.focus();
  }
  complete() {
    if (this.view) {
      this.view.focus();
      startCompletion(this.view);
    }
  }
  find() {
    if (this.view) openSearchPanel(this.view);
  }
}
