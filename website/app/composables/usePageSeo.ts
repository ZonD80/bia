// Title and description of a public page, repeated for link previews (Open Graph, X),
// with the page's own address as og:url and canonical link (as the cloud site does).
export function usePageSeo(page: { title: string; description: string }) {
  const { siteUrl } = useRuntimeConfig().public
  const route = useRoute()
  // pages are served with a trailing slash (static hosting)
  const url = `${siteUrl}${route.path.replace(/\/$/, '')}/`
  useSeoMeta({
    title: page.title,
    description: page.description,
    ogTitle: page.title,
    ogDescription: page.description,
    ogUrl: url,
    twitterTitle: page.title,
    twitterDescription: page.description,
  })
  useHead({ link: [{ rel: 'canonical', href: url }] })
}
