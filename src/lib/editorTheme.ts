import { EditorView } from "@codemirror/view";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { tags as t } from "@lezer/highlight";

// Clean light editor: white canvas, quiet gutters, blue accents, readable syntax colours.
export const cleanLightTheme = [
  EditorView.theme(
    {
      "&": { color: "#18181b", backgroundColor: "#ffffff", height: "100%" },
      ".cm-content": { caretColor: "#2563eb" },
      ".cm-cursor, .cm-dropCursor": { borderLeftColor: "#2563eb" },
      "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection": {
        backgroundColor: "#dbeafe",
      },
      ".cm-gutters": {
        backgroundColor: "#fafafa",
        color: "#a1a1aa",
        borderRight: "1px solid #ececef",
      },
      ".cm-activeLine": { backgroundColor: "#f7f7f8" },
      ".cm-activeLineGutter": { backgroundColor: "#f0f0f2", color: "#52525b" },
      ".cm-selectionMatch": { backgroundColor: "#fef3c7" },
      ".cm-matchingBracket, &.cm-focused .cm-matchingBracket": {
        backgroundColor: "#e0e7ff",
        outline: "1px solid #a5b4fc",
      },
      ".cm-foldPlaceholder": { backgroundColor: "#f4f4f5", border: "1px solid #e4e4e7", color: "#71717a" },
      ".cm-panels": { backgroundColor: "#fafafa", color: "#18181b", borderColor: "#e9e9ec" },
      ".cm-searchMatch": { backgroundColor: "#fef08a" },
      ".cm-searchMatch.cm-searchMatch-selected": { backgroundColor: "#fde68a" },
      ".cm-tooltip": { backgroundColor: "#ffffff", border: "1px solid #e4e4e7", borderRadius: "8px", boxShadow: "0 8px 24px rgba(16, 24, 40, 0.12)" },
      ".cm-tooltip-autocomplete > ul > li[aria-selected]": { backgroundColor: "#f2f2f4", color: "#18181b" },
    },
    { dark: false },
  ),
  syntaxHighlighting(
    HighlightStyle.define([
      { tag: t.keyword, color: "#7c3aed" },
      { tag: [t.name, t.deleted, t.character, t.macroName], color: "#18181b" },
      { tag: [t.propertyName], color: "#1d4ed8" },
      { tag: [t.function(t.variableName), t.labelName], color: "#1d4ed8" },
      { tag: [t.color, t.constant(t.name), t.standard(t.name)], color: "#b45309" },
      { tag: [t.definition(t.name), t.separator], color: "#18181b" },
      { tag: [t.typeName, t.className, t.number, t.changed, t.annotation, t.modifier, t.self, t.namespace], color: "#b45309" },
      { tag: [t.operator, t.operatorKeyword, t.url, t.escape, t.regexp, t.link, t.special(t.string)], color: "#0891b2" },
      { tag: [t.meta, t.comment], color: "#8a8a93", fontStyle: "italic" },
      { tag: t.strong, fontWeight: "600" },
      { tag: t.emphasis, fontStyle: "italic" },
      { tag: t.strikethrough, textDecoration: "line-through" },
      { tag: t.link, color: "#2563eb", textDecoration: "underline" },
      { tag: t.heading, fontWeight: "600", color: "#18181b" },
      { tag: [t.atom, t.bool, t.special(t.variableName)], color: "#b45309" },
      { tag: [t.processingInstruction, t.string, t.inserted], color: "#15803d" },
      { tag: t.invalid, color: "#dc2626" },
      { tag: [t.tagName], color: "#2563eb" },
      { tag: [t.attributeName], color: "#7c3aed" },
    ]),
  ),
];
