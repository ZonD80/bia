// "bia vs …" comparison pages (/compare, /compare/bia-vs-<id>). The same file lives in both sites
// (agent/website and platform/website); only cloudFrom's source differs. Texts: locales/<lng>/compare.json,
// items.<id>. Facts about other products come from their public pages, read in December 2026 (sources below).

// the smallest bia cloud computer a month, ex VAT (platform/website/app/data/site.ts PRICES.hosting), as the
// page's language writes it
const CLOUD_HOSTING = 14.99
export const cloudFrom = (locale: string) => (decimalComma(locale) ? CLOUD_HOSTING.toFixed(2).replace('.', ',') : CLOUD_HOSTING.toFixed(2))

// Yes, partly, no, or not described on the vendor's public pages
export type Mark = 'yes' | 'part' | 'no' | 'unk'
export const MATRIX_COLS = ['open', 'host', 'brain', 'accounts', 'computer', 'calls', 'leave'] as const
type Col = (typeof MATRIX_COLS)[number]

export const ROWS = ['kind', 'owner', 'source', 'runs', 'reach', 'abilities', 'memory', 'brain', 'leaving', 'people', 'price', 'best'] as const

export type Rival = {
  id: string
  // the short name in menus (brand names, the same in every language)
  name: string
  marks: Record<Col, Mark>
  sources: { label: string; url: string }[]
}

const m = (open: Mark, host: Mark, brain: Mark, accounts: Mark, computer: Mark, calls: Mark, leave: Mark) =>
  ({ open, host, brain, accounts, computer, calls, leave })

export const BIA_MARKS = m('yes', 'yes', 'yes', 'yes', 'yes', 'yes', 'yes')

// in the order of the comparisons menu
export const RIVALS: Rival[] = [
  { id: 'viktor', name: 'Viktor', marks: m('no', 'no', 'no', 'no', 'part', 'unk', 'no'), sources: [
    { label: 'Viktor home page', url: 'https://viktor.com/' },
    { label: 'Viktor comparisons and plans', url: 'https://viktor.com/compare' },
  ] },
  { id: 'claude-chat', name: 'Claude', marks: m('no', 'no', 'no', 'no', 'part', 'part', 'no'), sources: [
    { label: 'Claude product overview', url: 'https://claude.com/product/overview' },
    { label: 'Claude plans and pricing', url: 'https://claude.com/pricing' },
    { label: 'Claude help: chat search and memory', url: 'https://support.claude.com/en/articles/11817273' },
  ] },
  { id: 'chatgpt', name: 'ChatGPT', marks: m('no', 'no', 'no', 'no', 'part', 'part', 'no'), sources: [
    { label: 'ChatGPT pricing', url: 'https://chatgpt.com/pricing/' },
    { label: 'ChatGPT overview', url: 'https://chatgpt.com/overview' },
    { label: 'ChatGPT in Slack and Teams', url: 'https://chatgpt.com/features/chatgpt-in-slack-and-teams/' },
  ] },
  { id: 'claude-cowork', name: 'Claude Cowork', marks: m('no', 'no', 'no', 'no', 'part', 'unk', 'no'), sources: [
    { label: 'Claude Cowork', url: 'https://claude.com/product/cowork' },
    { label: 'Claude Tag docs: how it works', url: 'https://claude.com/docs/claude-tag/concepts/how-it-works' },
    { label: 'Claude plans and pricing', url: 'https://claude.com/pricing' },
  ] },
  { id: 'openclaw', name: 'OpenClaw', marks: m('yes', 'yes', 'yes', 'part', 'yes', 'unk', 'part'), sources: [
    { label: 'OpenClaw home page', url: 'https://openclaw.ai' },
    { label: 'OpenClaw docs: multiplayer', url: 'https://docs.openclaw.ai/start/multiplayer' },
    { label: 'OpenClaw docs: providers and hosting', url: 'https://docs.openclaw.ai/help/faq-first-run/providers-and-hosting' },
  ] },
  { id: 'claude-tag', name: 'Claude Tag', marks: m('no', 'no', 'no', 'no', 'part', 'unk', 'no'), sources: [
    { label: 'Claude Tag', url: 'https://claude.com/product/tag' },
    { label: 'Claude Tag docs', url: 'https://claude.com/docs/claude-tag/overview' },
    { label: 'Claude Tag docs: spend limits', url: 'https://claude.com/docs/claude-tag/admins/set-spend-limit' },
  ] },
  { id: 'tasklet', name: 'Tasklet', marks: m('no', 'no', 'unk', 'part', 'yes', 'unk', 'no'), sources: [
    { label: 'Tasklet home page', url: 'https://tasklet.ai' },
  ] },
  { id: 'lindy-teammate', name: 'Lindy Teammate', marks: m('no', 'no', 'part', 'part', 'part', 'yes', 'no'), sources: [
    { label: 'Lindy home page', url: 'https://lindy.ai' },
  ] },
  { id: 'grok-bot', name: 'Grok Bot', marks: m('no', 'no', 'no', 'no', 'yes', 'yes', 'no'), sources: [
    { label: 'Grok Bot', url: 'https://x.ai/bot' },
    { label: 'xAI: Grok Bot 1.0', url: 'https://x.ai/news/grok-bot-1-0' },
    { label: 'xAI docs: Team Bots', url: 'https://docs.x.ai/grok-bot/team-bots' },
  ] },
  { id: 'microsoft-copilot', name: 'Microsoft Copilot', marks: m('no', 'no', 'unk', 'no', 'part', 'unk', 'no'), sources: [
    { label: 'Microsoft 365 Copilot pricing', url: 'https://www.microsoft.com/en-us/microsoft-365-copilot/pricing/enterprise' },
  ] },
  { id: 'superhuman-go', name: 'Superhuman Go', marks: m('no', 'no', 'unk', 'no', 'no', 'unk', 'no'), sources: [
    { label: 'Superhuman Go', url: 'https://superhuman.com/go' },
    { label: 'Superhuman Go plans', url: 'https://superhuman.com/plans/go' },
  ] },
  { id: 'coworker', name: 'coworker.ai', marks: m('no', 'unk', 'unk', 'no', 'part', 'unk', 'no'), sources: [
    { label: 'coworker.ai home page', url: 'https://coworker.ai/' },
    { label: 'coworker.ai pricing', url: 'https://coworker.ai/pricing' },
    { label: 'coworker.ai security', url: 'https://coworker.ai/security' },
  ] },
]

export const compareSlug = (id: string) => `bia-vs-${id}`
export const comparePaths = () => ['/compare', ...RIVALS.map((r) => `/compare/${compareSlug(r.id)}`)]
export const rivalBySlug = (slug: string) => RIVALS.find((r) => compareSlug(r.id) === slug)
