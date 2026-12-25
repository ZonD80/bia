// "bia vs …" comparison pages (/compare, /compare/bia-vs-<id>). The same file lives in both sites
// (agent/website and platform/website); only cloudFrom's source differs. Texts: locales/<lng>/compare.json,
// items.<id>: every rival has its own table (rows), built from the promises it advertises. Facts about other products come from their public pages, read in December 2026 (sources below).

// the smallest bia cloud computer a month, ex VAT (platform/website/app/data/site.ts PRICES.hosting), as the
// page's language writes it
const CLOUD_HOSTING = 14.99
export const cloudFrom = (locale: string) => (decimalComma(locale) ? CLOUD_HOSTING.toFixed(2).replace('.', ',') : CLOUD_HOSTING.toFixed(2))

// Yes, partly, no, or not described on the vendor's public pages
export type Mark = 'yes' | 'part' | 'no' | 'unk'
export const MATRIX_COLS = ['open', 'host', 'brain', 'accounts', 'computer', 'calls', 'leave'] as const
type Col = (typeof MATRIX_COLS)[number]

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
  { id: 'chatgpt', name: 'ChatGPT', marks: m('no', 'no', 'no', 'part', 'yes', 'yes', 'part'), sources: [
    { label: 'ChatGPT overview', url: 'https://chatgpt.com/overview' },
    { label: 'ChatGPT: Dots', url: 'https://chatgpt.com/features/dots/' },
    { label: 'ChatGPT pricing', url: 'https://chatgpt.com/pricing/' },
  ] },
  { id: 'claude', name: 'Claude', marks: m('no', 'no', 'no', 'part', 'yes', 'part', 'part'), sources: [
    { label: 'Claude product overview', url: 'https://claude.com/product/overview' },
    { label: 'Claude Cowork', url: 'https://claude.com/product/cowork' },
    { label: 'Claude Duet', url: 'https://claude.com/product/claude-duet' },
    { label: 'Claude Tag', url: 'https://claude.com/product/tag' },
    { label: 'Claude plans and pricing', url: 'https://claude.com/pricing' },
  ] },
  { id: 'gemini', name: 'Gemini', marks: m('no', 'no', 'no', 'no', 'part', 'part', 'unk'), sources: [
    { label: 'Gemini agent', url: 'https://gemini.google/overview/agent/' },
    { label: 'Gemini release notes', url: 'https://support.google.com/gemini/answer/17171264' },
    { label: 'Gemini help: tasks and where they are available', url: 'https://support.google.com/gemini/answer/16596215' },
  ] },
  { id: 'muse', name: 'Muse', marks: m('no', 'no', 'no', 'part', 'yes', 'yes', 'part'), sources: [
    { label: 'Muse', url: 'https://muse.ai' },
    { label: 'Meta: Introducing Muse', url: 'https://about.fb.com/news/2026/09/introducing-muse-personal-ai-agent/' },
    { label: 'Wikipedia: Muse (pricing, training default)', url: 'https://en.wikipedia.org/wiki/Muse_(AI_agent)' },
  ] },
  { id: 'grok-bot', name: 'Grok Bot', marks: m('no', 'no', 'no', 'no', 'yes', 'part', 'no'), sources: [
    { label: 'Grok Bot', url: 'https://x.ai/bot' },
    { label: 'xAI: Grok Bot 1.0', url: 'https://x.ai/news/grok-bot-1-0' },
  ] },
  { id: 'hermes-agent', name: 'Hermes Agent', marks: m('yes', 'yes', 'yes', 'part', 'part', 'part', 'part'), sources: [
    { label: 'Hermes Agent home page and plans', url: 'https://hermes-agent.nousresearch.com/' },
    { label: 'Hermes Agent docs', url: 'https://hermes-agent.nousresearch.com/docs/' },
    { label: 'Hermes Agent docs: messaging', url: 'https://hermes-agent.nousresearch.com/docs/user-guide/messaging' },
    { label: 'Hermes Agent on GitHub', url: 'https://github.com/NousResearch/hermes-agent' },
  ] },
  { id: 'openclaw', name: 'OpenClaw', marks: m('yes', 'yes', 'yes', 'part', 'part', 'yes', 'yes'), sources: [
    { label: 'OpenClaw home page', url: 'https://openclaw.ai' },
    { label: 'OpenClaw docs: security', url: 'https://docs.openclaw.ai/gateway/security' },
    { label: 'OpenClaw docs: backup', url: 'https://docs.openclaw.ai/cli/backup' },
  ] },
  { id: 'viktor', name: 'Viktor', marks: m('no', 'no', 'part', 'part', 'yes', 'unk', 'part'), sources: [
    { label: 'Viktor home page', url: 'https://viktor.com/' },
    { label: 'Viktor pricing', url: 'https://viktor.com/pricing' },
  ] },
  { id: 'tasklet', name: 'Tasklet', marks: m('no', 'no', 'part', 'part', 'yes', 'part', 'no'), sources: [
    { label: 'Tasklet home page', url: 'https://tasklet.ai' },
    { label: 'Tasklet pricing', url: 'https://tasklet.ai/pricing' },
  ] },
  { id: 'lindy-teammate', name: 'Lindy', marks: m('no', 'no', 'part', 'part', 'part', 'yes', 'no'), sources: [
    { label: 'Lindy home page', url: 'https://www.lindy.ai' },
    { label: 'Lindy pricing', url: 'https://www.lindy.ai/pricing' },
  ] },
  { id: 'microsoft-copilot', name: 'Microsoft 365 Copilot', marks: m('no', 'no', 'part', 'part', 'part', 'unk', 'no'), sources: [
    { label: 'Microsoft 365 Copilot', url: 'https://www.microsoft.com/en-us/microsoft-365-copilot' },
    { label: 'Microsoft 365 Copilot pricing', url: 'https://www.microsoft.com/en-us/microsoft-365-copilot/pricing/enterprise' },
  ] },
  { id: 'superhuman-go', name: 'Superhuman Go', marks: m('no', 'no', 'unk', 'no', 'no', 'unk', 'no'), sources: [
    { label: 'Superhuman Go', url: 'https://superhuman.com/go' },
    { label: 'Superhuman Go plans', url: 'https://superhuman.com/plans/go' },
  ] },
  { id: 'coworker', name: 'coworker.ai', marks: m('no', 'part', 'part', 'no', 'part', 'unk', 'no'), sources: [
    { label: 'coworker.ai home page', url: 'https://coworker.ai/' },
    { label: 'coworker.ai pricing', url: 'https://coworker.ai/pricing' },
  ] },
]

export const compareSlug = (id: string) => `bia-vs-${id}`
export const comparePaths = () => ['/compare', ...RIVALS.map((r) => `/compare/${compareSlug(r.id)}`)]
export const rivalBySlug = (slug: string) => RIVALS.find((r) => compareSlug(r.id) === slug)
