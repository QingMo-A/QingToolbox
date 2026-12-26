const KEYWORD = /验证码|校验码|动态码|动态密码|确认码|安全码|verification code|security code|passcode|\bcode\b|\botp\b|\bpin\b/i
// 4–8 letters and digits with at least one digit, not part of a longer word.
const TOKEN = /(?<![A-Za-z\d])(?=[A-Za-z]*\d)[A-Za-z\d]{4,8}(?![A-Za-z\d])/g

/**
 * The one-time code a message carries, if it reads like one: a keyword such as
 * "验证码" or "code" and a short digit token. The token right after the keyword
 * wins over earlier numbers such as dates; plain digits win over mixed tokens.
 */
export function verificationCode(text: string): string | null {
  const keyword = KEYWORD.exec(text)
  if (!keyword) return null
  const tokens = [...text.matchAll(TOKEN)].map(match => ({ value: match[0], at: match.index ?? 0 }))
  const pick = (list: typeof tokens) => (list.find(token => /^\d+$/.test(token.value)) ?? list[0])?.value
  const end = keyword.index + keyword[0].length
  return pick(tokens.filter(token => token.at >= end)) ?? pick(tokens.filter(token => token.at < end).reverse()) ?? null
}
