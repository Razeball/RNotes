#!/usr/bin/env node
/**
 * Fails if a colour is written anywhere but the palette.
 */

import { readFileSync, readdirSync, statSync } from 'node:fs'
import { join, dirname, relative } from 'node:path'
import { fileURLToPath } from 'node:url'

const PROJECT_ROOT = join(dirname(fileURLToPath(import.meta.url)), '..')
const SOURCE_DIR = join(PROJECT_ROOT, 'src')

const PALETTE = join(SOURCE_DIR, 'styles', 'theme.css')
const SPLASH_DIR = join(SOURCE_DIR, 'splash')

const COLOUR =
  '(?:#[0-9a-fA-F]{3,8}\\b|\\b(?:rgb|rgba|hsl|hsla)\\s*\\(|' +
  '\\b(?:white|black|silver|gray|grey|maroon|navy|teal|olive|lime|aqua|fuchsia|purple|yellow|orange|red|green|blue)\\b)'

const PAINTS =
  '(?:color|background|background-color|backgroundColor|border|border-[a-z-]+|border[A-Z][A-Za-z]*|' +
  'outline|outline-[a-z-]+|outline[A-Z][A-Za-z]*|fill|stroke|box-shadow|boxShadow|' +
  'text-decoration-color|textDecorationColor|caret-color|caretColor|text-shadow|textShadow|accent-color)'

const PAINTED_COLOUR = new RegExp(`(?:^|[^-\\w])${PAINTS}\\s*[:=]\\s*[^;,}\\n]*${COLOUR}`)

const USER_COLOUR = /colorOptions|value === 'white'|\.color\s*(?:=|\?\?)\s*'(?:red|blue|white|black|green)'|color:\s*'(?:red|blue|white|black|green)'\s*(?:,|\})|color\??:\s*["'](?:red|blue|white|black|green)["']\s*\|/

const stripComments = (text) =>
  text.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, ' ')).replace(/(^|[^:])\/\/[^\n]*/g, '$1')

const files = []
const walk = (dir) => {
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry)
    if (statSync(full).isDirectory()) {
      if (full !== SPLASH_DIR) walk(full)
    } else if (/\.(css|tsx?|jsx?)$/.test(full) && full !== PALETTE) {
      files.push(full)
    }
  }
}
walk(SOURCE_DIR)

const offences = []
for (const file of files) {
  const lines = stripComments(readFileSync(file, 'utf8')).split('\n')
  let printDepth = 0
  let braceDepth = 0
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]
    if (/@media\s+print/.test(line)) printDepth = braceDepth + 1
    braceDepth += (line.match(/\{/g) || []).length - (line.match(/\}/g) || []).length
    if (printDepth && braceDepth < printDepth) printDepth = 0
    if (printDepth) continue

    if (!PAINTED_COLOUR.test(line)) continue
    if (USER_COLOUR.test(line)) continue

    offences.push(`${relative(PROJECT_ROOT, file)}:${i + 1}  ${line.trim()}`)
  }
}

if (offences.length) {
  console.error(`theme check failed: ${offences.length} colour(s) written outside src/styles/theme.css\n`)
  for (const o of offences) console.error('  ' + o)
  console.error('\nAdd a token to src/styles/theme.css and use var(--rn-...) instead.')
  process.exit(1)
}

console.log(`theme check passed: ${files.length} files, every colour comes from the palette.`)
