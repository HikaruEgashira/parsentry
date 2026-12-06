// Monaco, trimmed to what the screen needs: the scan-input field (a candidate's
// inputs before its scan starts), with completion of local clones, GitHub
// repositories discovery has seen, frameworks and input prefixes. Bundled from npm by the server (src/monaco.ts)
// and loaded on demand from /monaco/editor.js, so the rest of the screen and
// the static demo do not carry it.
import * as monaco from "monaco-editor/editor/editor.api";
import "monaco-editor/editor/contrib/suggest/browser/suggestController";
import "monaco-editor/editor/contrib/placeholderText/browser/placeholderText.contribution";
import "monaco-editor/editor/contrib/wordOperations/browser/wordOperations";
import "monaco-editor/editor/contrib/clipboard/browser/clipboard";
import "monaco-editor/editor/contrib/linesOperations/browser/linesOperations";

export type Item = { label: string; kind: "path" | "repo" | "org" | "framework" | "prefix" | "url" | "host" | "keyword"; detail?: string };
export type Source = () => Promise<{ home: string; items: Item[] }>;
export interface Field {
  value(): string;
  setValue(v: string): void;
  focus(): void;
  dispose(): void;
}
export interface Options {
  value?: string;
  placeholder?: string;
  source: Source;
  onModEnter?: (v: string) => void;
  onChange?: (v: string) => void;
}

(self as unknown as { MonacoEnvironment: unknown }).MonacoEnvironment = {
  getWorkerUrl: () => "/monaco/editor.worker.js",
};

const LANG = "parsentry-inputs";
monaco.languages.register({ id: LANG });
monaco.languages.setMonarchTokensProvider(LANG, {
  tokenizer: {
    root: [
      [/^\s*(url|framework):/, "keyword"],
      [/https?:\/\/\S+/, "string"],
      [/#.*$/, "comment"],
    ],
  },
});

// Monaco takes #rrggbb only: let a canvas normalise whatever the stylesheet says.
const ctx = document.createElement("canvas").getContext("2d")!;
const css = (n: string) => {
  ctx.fillStyle = "#888888";
  ctx.fillStyle = getComputedStyle(document.documentElement).getPropertyValue(n).trim() || "#888888";
  return String(ctx.fillStyle).startsWith("#") ? String(ctx.fillStyle) : "#888888";
};
const font = (n: string) => getComputedStyle(document.documentElement).getPropertyValue(n).trim();
function applyTheme() {
  const dark = getComputedStyle(document.documentElement).colorScheme.includes("dark");
  // Colours come from the screen's tokens, so the editor follows the theme toggle.
  monaco.editor.defineTheme("parsentry", {
    base: dark ? "vs-dark" : "vs",
    inherit: true,
    rules: [
      { token: "keyword", foreground: css("--brand").replace("#", "") },
      { token: "string", foreground: css("--info").replace("#", "") },
      { token: "comment", foreground: css("--dim").replace("#", "") },
    ],
    colors: {
      "editor.background": css("--background"),
      "editor.foreground": css("--foreground"),
      "editorCursor.foreground": css("--foreground"),
      "editor.lineHighlightBackground": css("--background"),
      "editorWidget.background": css("--card"),
      "editorWidget.border": css("--border"),
      "editorSuggestWidget.background": css("--card"),
      "editorSuggestWidget.border": css("--border"),
      "editorSuggestWidget.selectedBackground": css("--accent"),
      "editorSuggestWidget.highlightForeground": css("--brand"),
      "editorSuggestWidget.focusHighlightForeground": css("--brand"),
      "editor.placeholder.foreground": css("--dim"),
      focusBorder: "#00000000",
    },
  });
  monaco.editor.setTheme("parsentry");
}
applyTheme();
new MutationObserver(applyTheme).observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
matchMedia("(prefers-color-scheme: dark)").addEventListener("change", applyTheme);

const KIND: Record<Item["kind"], monaco.languages.CompletionItemKind> = {
  path: monaco.languages.CompletionItemKind.Folder,
  repo: monaco.languages.CompletionItemKind.Module,
  org: monaco.languages.CompletionItemKind.Class,
  framework: monaco.languages.CompletionItemKind.Enum,
  prefix: monaco.languages.CompletionItemKind.Keyword,
  url: monaco.languages.CompletionItemKind.Reference,
  host: monaco.languages.CompletionItemKind.Reference,
  keyword: monaco.languages.CompletionItemKind.Text,
};
const PREFIXES: Item[] = [
  { label: "framework:", kind: "prefix", detail: "a framework to evaluate against" },
  { label: "url:https://", kind: "prefix", detail: "one GET (e.g. an OpenAPI document)" },
];

// One provider for the language; each model says which field it belongs to.
const fields = new Map<string, Options>();
monaco.languages.registerCompletionItemProvider(LANG, {
  triggerCharacters: ["/", ":", "~", "."],
  async provideCompletionItems(model, pos) {
    const o = fields.get(model.uri.toString());
    if (!o) return { suggestions: [] };
    const line = model.getLineContent(pos.lineNumber);
    // A line is one value (keywords may hold spaces): complete from its first character.
    const start = line.length - line.trimStart().length + 1;
    const typed = line.slice(start - 1, pos.column - 1);
    const range = new monaco.Range(pos.lineNumber, start, pos.lineNumber, pos.column);
    const { home, items } = await o.source().catch(() => ({ home: "", items: [] as Item[] }));
    const tilde = typed.startsWith("~") && home;
    const pool = [...PREFIXES, ...items.filter((i) => i.kind !== "org" && i.kind !== "keyword")];
    return {
      suggestions: pool.map((i, n) => {
        const label = tilde && i.label.startsWith(home) ? `~${i.label.slice(home.length)}` : i.label;
        return {
          label,
          kind: KIND[i.kind],
          detail: i.detail,
          insertText: label,
          range,
          sortText: String(n).padStart(5, "0"),
          command: i.kind === "prefix" ? { id: "editor.action.triggerSuggest", title: "" } : undefined,
        };
      }),
    };
  },
});

let seq = 0;
export function create(host: HTMLElement, o: Options): Field {
  const model = monaco.editor.createModel(o.value ?? "", LANG, monaco.Uri.parse(`inmemory://parsentry/${++seq}`));
  fields.set(model.uri.toString(), o);
  host.classList.add("monaco-field");
  const ed = monaco.editor.create(host, {
    model,
    placeholder: o.placeholder,
    fontFamily: font("--font-mono"),
    fontSize: 12,
    lineHeight: 20,
    padding: { top: 5, bottom: 5 },
    lineNumbers: "off",
    glyphMargin: false,
    folding: false,
    lineDecorationsWidth: 8,
    lineNumbersMinChars: 0,
    minimap: { enabled: false },
    overviewRulerLanes: 0,
    overviewRulerBorder: false,
    hideCursorInOverviewRuler: true,
    renderLineHighlight: "none",
    scrollBeyondLastLine: false,
    scrollbar: { vertical: "auto", horizontal: "hidden", alwaysConsumeMouseWheel: false, useShadows: false },
    wordWrap: "on",
    automaticLayout: true,
    fixedOverflowWidgets: true,
    contextmenu: false,
    links: false,
    occurrencesHighlight: "off",
    selectionHighlight: false,
    unicodeHighlight: { ambiguousCharacters: false, invisibleCharacters: false },
    wordBasedSuggestions: "off",
    quickSuggestions: { other: true, comments: false, strings: true },
    suggestOnTriggerCharacters: true,
    acceptSuggestionOnEnter: "on",
    tabCompletion: "on",
    suggest: { showWords: false, filterGraceful: true, localityBonus: false },
    ariaLabel: o.placeholder,
  });
  const value = () => model.getValue();
  // ⌘/Ctrl+Enter before Monaco's own binding for it (insert line after).
  ed.onKeyDown((e) => {
    if (e.keyCode === monaco.KeyCode.Enter && (e.metaKey || e.ctrlKey) && o.onModEnter) {
      e.preventDefault();
      e.stopPropagation();
      o.onModEnter(value());
    }
  });
  model.onDidChangeContent(() => o.onChange?.(value()));
  // Grow with the content, from 4 lines up to 14.
  const fit = () => (host.style.height = `${Math.min(Math.max(ed.getContentHeight(), 90), 290)}px`);
  ed.onDidContentSizeChange(fit);
  fit();
  return {
    value,
    setValue: (v) => model.setValue(v),
    focus: () => ed.focus(),
    dispose: () => {
      fields.delete(model.uri.toString());
      ed.dispose();
      model.dispose();
    },
  };
}
