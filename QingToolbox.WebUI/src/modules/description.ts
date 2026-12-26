/** Module metadata is untrusted: render text/link nodes, never HTML. */
export type DescriptionPart = { text: string; url?: string }
export function safeDescriptionUrl(value: unknown): string | null {
  if (typeof value !== 'string' || value.length > 4096 || !/^https?:\/\//i.test(value) || /[\s\u0000-\u001f\u007f-\u009f\\]/u.test(value)) return null
  try {
    const url = new URL(value)
    return ['https:', 'http:'].includes(url.protocol) && url.hostname && !url.username && !url.password ? url.href : null
  } catch { return null }
}
const lineBreaks = (text: string) => text.replace(/\r\n?/g, '\n').replace(/\\n|\/n/g, '\n')

export function descriptionParts(description: string): DescriptionPart[] {
  const source = description.slice(0, 16384)
  const parts: DescriptionPart[] = []
  const pattern = /\[([^\]\r\n]{1,512})\]\(([^()\r\n]*)\)|https?:\/\/[^\s<>"'\[\]，。；！？、]+/gi
  let offset = 0
  const text = (value: string) => { if (value) parts.push({ text: lineBreaks(value) }) }
  for (const match of source.matchAll(pattern)) {
    text(source.slice(offset, match.index))
    const labelled = match[1] !== undefined
    let candidate = labelled ? match[2] : match[0]
    let suffix = ''
    if (!labelled) {
      // Sentence punctuation is not part of a bare URL. Balanced parentheses
      // inside URLs survive; an outer closing parenthesis remains plain text.
      while (/[.,;!?]$/.test(candidate) || (candidate.endsWith(')') && candidate.split(')').length > candidate.split('(').length)) {
        suffix = candidate.slice(-1) + suffix; candidate = candidate.slice(0, -1)
      }
    }
    const url = safeDescriptionUrl(candidate)
    if (url) parts.push({ text: labelled ? lineBreaks(match[1]) : candidate, url })
    else text(labelled ? match[0] : candidate)
    text(suffix)
    offset = match.index! + match[0].length
  }
  text(source.slice(offset))
  return parts
}
