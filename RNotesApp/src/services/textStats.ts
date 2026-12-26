import { Node, Range, Text, type Ancestor, type Descendant, type Point } from 'slate'

/** What the status bar can count. The same value is stored in settings as `text_counter`. */
export type TextUnit = 'characters' | 'words'

export type TextStats = Record<TextUnit, number>

/**
 * A word is a run of non-space text with at least one letter or digit in it, so a lone dash or
 * bullet is not one, and "well-known" or "3.14" is one — what word processors report.
 */
function countWords(text: string): number {
  let words = 0
  for (const token of text.split(/\s+/)) {
    if (/[\p{L}\p{N}]/u.test(token)) words++
  }
  return words
}

/**
 * Keyed by the block node itself: Slate's tree is immutable, so an untouched block keeps its
 * reference and its count. Typing recounts one block, not the document.
 */
const cache = new WeakMap<object, TextStats>()

function countNode(node: Descendant): TextStats {
  if (Text.isText(node)) return { characters: node.text.length, words: countWords(node.text) }

  const cached = cache.get(node)
  if (cached) return cached

  // A block of text is read as one string, because a word can be split across runs (half of it
  // bold) or by a page spacer. Its parents add up instead: two table cells are never one word.
  const children = node.children as Descendant[]
  let stats: TextStats
  if (children.some((child) => Text.isText(child))) {
    const text = Node.string(node)
    stats = { characters: text.length, words: countWords(text) }
  } else {
    stats = countText(children)
  }
  cache.set(node, stats)
  return stats
}

/** Characters and words of a whole document. */
export function countText(nodes: Descendant[]): TextStats {
  const total: TextStats = { characters: 0, words: 0 }
  for (const node of nodes) {
    const stats = countNode(node)
    total.characters += stats.characters
    total.words += stats.words
  }
  return total
}

/** The part of one top-level block between two points of the document that fall inside it. */
function countSlice(block: Descendant, start: Point | null, end: Point | null): TextStats {
  const root = { children: [block] } as unknown as Ancestor
  const inRoot = (point: Point): Point => ({ path: [0, ...point.path.slice(1)], offset: point.offset })
  const [, lastPath] = Node.last(root, [])
  const range = {
    anchor: start ? inRoot(start) : { path: Node.first(root, [])[1], offset: 0 },
    focus: end ? inRoot(end) : { path: lastPath, offset: Node.string(Node.get(root, lastPath)).length },
  }
  return countText(Node.fragment(root as never, range))
}

/**
 * Characters and words inside `selection`, or `null` when nothing is selected. A word selected in
 * part counts as one. Only the two blocks at the ends are cut; the ones between them are whole and
 * come from the cache, which matters because dragging a selection runs this on every move.
 */
export function countSelection(nodes: Descendant[], selection: Range | null): TextStats | null {
  if (!selection || Range.isCollapsed(selection)) return null
  const [start, end] = Range.edges(selection)
  const first = start.path[0]
  const last = end.path[0]
  if (!nodes[first] || !nodes[last]) return null
  if (first === last) return countSlice(nodes[first], start, end)

  const parts = [
    countSlice(nodes[first], start, null),
    countText(nodes.slice(first + 1, last)),
    countSlice(nodes[last], null, end),
  ]
  return {
    characters: parts.reduce((sum, part) => sum + part.characters, 0),
    words: parts.reduce((sum, part) => sum + part.words, 0),
  }
}
