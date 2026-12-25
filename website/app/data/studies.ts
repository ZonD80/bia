// The two preprints behind /studies and the home page's research cards. Texts: locales/<lng>/studies.json (public, company).
export interface Study { id: 'public' | 'company'; paper: string; doi: string; data: string }

export const STUDIES: Study[] = [
  {
    id: 'public',
    paper: 'Launching Agents as Persons: A Month in Public and a Controlled Rerun of the Social-Harness Benchmark',
    doi: '10.5281/zenodo.24400811',
    data: 'https://zond80.github.io/bia-paper-1/',
  },
  {
    id: 'company',
    paper: 'Social Behavior and Community Norms in an Autonomous Company: How Rules Spread, Persist and Are Obeyed over a Long Horizon',
    doi: '10.5281/zenodo.25234219',
    data: 'https://zond80.github.io/bia-paper-2/',
  },
]
