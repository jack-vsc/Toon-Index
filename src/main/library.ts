import { app } from 'electron'
import { randomUUID } from 'node:crypto'
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { readFile } from 'node:fs/promises'
import { join } from 'node:path'
import type { CatalogSite } from '../shared/catalog'
import { DOWNLOADED_MODEL, type LibraryEntry, type SaveLibraryInput } from '../shared/types'
import { MAX_SOURCES } from '../shared/updates'
import { cleanWorkName, findWork, formatOf, sourceKey, isVolumeName, normalizeName, parseChapterName, sameName, withName, type Shelf, type Work, type WorkFormat, type WorkInfo, type WorkUnit } from '../shared/works'
import { forgetReading, moveReading } from './reading'
import { getSettings } from './settings'
import { currentModelLabel } from './translate'

type StoredEntry = Omit<LibraryEntry, 'cover'>

const root = (): string => join(app.getPath('userData'), 'library')
/** Every work ever indexed, with the names it was seen under; kept when its last chapter goes, to recognize it later. */
const worksPath = (): string => join(root(), 'works.json')
const entryDir = (id: string): string => {
  if (!/^[a-f0-9-]+$/i.test(id)) throw new Error('ID inválido')
  return join(root(), id)
}

export function listWorks(): Work[] {
  try {
    return (JSON.parse(readFileSync(worksPath(), 'utf8')) as { works: Work[] }).works
  } catch {
    return []
  }
}

function saveWorks(works: Work[]): void {
  mkdirSync(root(), { recursive: true })
  writeFileSync(worksPath(), JSON.stringify({ works }, null, 2))
}

/** The work a chapter named `name` belongs to, created when no known name matches; learns the name. */
/** A new work starts numbered in volumes when its first file is a volume ("… Volume 08.pdf"); the editor changes it. */
export function indexWork(name: string, format: WorkFormat = 'comic', unit: WorkUnit = 'chapter'): string {
  const works = listWorks()
  const clean = cleanWorkName(name) || 'Sem nome'
  const found = findWork(works, clean, format)
  if (found) {
    saveWorks(works.map((w) => (w.id === found.id ? withName(w, clean) : w)))
    return found.id
  }
  const work: Work = { id: randomUUID(), names: [clean], createdAt: Date.now(), ...(format === 'novel' && { format }), ...(unit === 'volume' && { unit }) }
  saveWorks([...works, work])
  return work.id
}

export function readMeta(id: string): StoredEntry {
  return JSON.parse(readFileSync(join(entryDir(id), 'meta.json'), 'utf8')) as StoredEntry
}

function writeMeta(meta: StoredEntry): void {
  writeFileSync(join(entryDir(meta.id), 'meta.json'), JSON.stringify(meta, null, 2))
}

export function listLibrary(): LibraryEntry[] {
  if (!existsSync(root())) return []
  const entries: LibraryEntry[] = []
  for (const id of readdirSync(root())) {
    const dir = join(root(), id)
    if (!existsSync(join(dir, 'meta.json'))) continue
    try {
      let meta = readMeta(id)
      // Chapters saved before works existed are indexed the first time they are listed.
      if (!meta.workId) {
        const parsed = parseChapterName(meta.fileName, meta.source)
        meta = { ...meta, workId: indexWork(parsed.work), chapter: parsed.chapter }
        writeMeta(meta)
      }
      // Saved before volume numbers were read ("Name - Volume 07"): the number is filled in once.
      if (meta.chapter == null) {
        const parsed = parseChapterName(meta.fileName, meta.source)
        if (parsed.chapter != null) {
          meta = { ...meta, chapter: parsed.chapter }
          writeMeta(meta)
        }
      }
      const coverPath = join(dir, 'cover.jpg')
      const cover = existsSync(coverPath) ? `data:image/jpeg;base64,${readFileSync(coverPath).toString('base64')}` : ''
      entries.push({ ...meta, cover })
    } catch {
      // Incomplete entry (e.g. app closed mid-save); ignore it.
    }
  }
  return entries.sort((a, b) => b.createdAt - a.createdAt)
}

export function saveToLibrary(input: SaveLibraryInput): LibraryEntry {
  const settings = getSettings()
  const id = randomUUID()
  const dir = entryDir(id)
  mkdirSync(dir, { recursive: true })

  writeFileSync(join(dir, 'original.pdf'), input.original)
  writeFileSync(join(dir, 'translated.pdf'), input.translated)
  writeFileSync(join(dir, 'cover.jpg'), input.coverJpeg)

  const parsed = parseChapterName(input.fileName, input.source)
  const meta: StoredEntry = {
    id,
    title: input.fileName.replace(/\.pdf$/i, ''),
    fileName: input.fileName,
    createdAt: Date.now(),
    pageCount: input.pageCount,
    translatedPages: input.translatedPages,
    sourceLanguage: input.downloaded ? settings.targetLanguage : settings.sourceLanguage,
    targetLanguage: settings.targetLanguage,
    model: input.downloaded ? DOWNLOADED_MODEL : currentModelLabel(),
    workId: indexWork(parsed.work, input.novel ? 'novel' : 'comic', input.novel && isVolumeName(input.fileName) ? 'volume' : 'chapter'),
    chapter: parsed.chapter,
    ...(input.source ? { source: input.source } : {})
  }
  // Written last so a half-saved entry never shows up in the list.
  writeMeta(meta)
  // The chapter saved again from the same site replaces the old copy; one from another site stays
  // beside it as another version, for the person to keep or delete.
  const site = hostOf(meta.source)
  if (site && meta.chapter !== null) {
    for (const other of readdirSync(root())) {
      if (other === id || !existsSync(join(root(), other, 'meta.json'))) continue
      let old: StoredEntry
      try {
        old = readMeta(other)
      } catch {
        continue
      }
      // Far fewer pages is a download that went wrong (a reader that opened at its end): both stay.
      const shorter = old.pageCount > 0 && meta.pageCount < old.pageCount * 0.6
      if (old.workId === meta.workId && old.chapter === meta.chapter && hostOf(old.source) === site && !shorter) deleteFromLibrary(other)
    }
  }
  return { ...meta, cover: `data:image/jpeg;base64,${Buffer.from(input.coverJpeg).toString('base64')}` }
}

/** Replaces a work's names (the first is shown); a name another work had moves to this one. */
export function setWorkNames(workId: string, names: string[], byHand = false): Work[] {
  const clean = [...new Map(names.map((n) => n.trim()).filter(Boolean).map((n) => [normalizeName(n), n])).values()]
  if (!clean.length) throw new Error('A obra precisa de pelo menos um nome.')
  const keys = new Set(clean.map(normalizeName))
  const all = listWorks()
  const format = formatOf(all.find((w) => w.id === workId)!)
  // The novel keeps the names it shares with its manga.
  const works = all.map((w) =>
    w.id === workId
      ? { ...w, names: clean, ...(byHand && { namedByHand: true }) }
      : formatOf(w) === format
        ? { ...w, names: w.names.filter((n) => !keys.has(normalizeName(n))) }
        : w
  )
  saveWorks(works)
  return works
}

/** A work's own cover, from the catalog sites; the library shows its latest chapter's otherwise. */
const workCoverPath = (workId: string): string => {
  if (!/^[a-f0-9-]+$/i.test(workId)) throw new Error('ID inválido')
  return join(root(), 'work-covers', `${workId}.jpg`)
}

export function readWorkCover(workId: string): Buffer | null {
  const path = workCoverPath(workId)
  return existsSync(path) ? readFileSync(path) : null
}

export function hasWorkCover(workId: string): boolean {
  return existsSync(workCoverPath(workId))
}

export function saveWorkCover(workId: string, jpeg: Buffer): void {
  mkdirSync(join(root(), 'work-covers'), { recursive: true })
  writeFileSync(workCoverPath(workId), jpeg)
}

/** By work id, the covers of works that have one, as data URLs for the library. */
export function workCovers(): Record<string, string> {
  const covers: Record<string, string> = {}
  for (const work of listWorks()) {
    const jpeg = readWorkCover(work.id)
    if (jpeg) covers[work.id] = `data:image/jpeg;base64,${jpeg.toString('base64')}`
  }
  return covers
}

/**
 * What the catalog sites know of a work: names no other work of its kind has, its pages there (after the
 * ones set by hand, up to the limit) and a cover. Notes the lookup either way.
 */
export function applyCatalog(
  workId: string,
  found: { names: string[]; sources: string[]; sites: CatalogSite[]; cover: Buffer | null }
): Work[] {
  const all = listWorks()
  const work = all.find((w) => w.id === workId)
  if (!work) throw new Error('Obra não encontrada.')
  const taken = new Set(
    all.filter((w) => w.id !== workId && formatOf(w) === formatOf(work)).flatMap((w) => w.names.map(normalizeName))
  )
  // Very short names ("Item") would catch chapters of other works.
  const names = found.names.filter((n) => normalizeName(n).length >= 4 && !taken.has(normalizeName(n)))
  const sources = [...new Set([...(work.sources ?? []), ...found.sources])].slice(0, MAX_SOURCES)
  const named = names.reduce(withName, work)
  // A name chosen by hand stays first, even past a longer one that starts the same ("Ao Ashi" does not
  // turn into "Ao Ashi - Playmaker").
  const chosen = work.names[0]
  if (work.namedByHand && chosen && named.names[0] !== chosen) named.names = [chosen, ...named.names.filter((n) => n !== chosen)]
  const updated: Work = {
    ...named,
    ...(sources.length && { sources }),
    catalog: { checkedAt: Date.now(), sites: [...new Set([...(work.catalog?.sites ?? []), ...found.sites])] }
  }
  if (found.cover) saveWorkCover(workId, found.cover)
  const works = all.map((w) => (w.id === workId ? updated : w))
  saveWorks(works)
  return mergeDuplicateWorks() ?? works
}

/** A work brought up to date from a site: as applyCatalog, plus the name it is shown by and what the site says of it. */
export function saveWorkInfo(
  workId: string,
  found: { title: string | null; names: string[]; sources: string[]; sites: CatalogSite[]; cover: Buffer | null; info: WorkInfo }
): Work[] {
  applyCatalog(workId, found)
  const works = listWorks().map((w) => {
    if (w.id !== workId) return w
    // Shown first, written as the site writes it, when it is one of its names (no other work has it).
    const at = found.title && !w.namedByHand ? w.names.findIndex((n) => sameName(n, found.title!)) : -1
    return { ...w, names: at >= 0 ? [found.title!, ...w.names.filter((_, i) => i !== at)] : w.names, info: found.info }
  })
  saveWorks(works)
  return mergeDuplicateWorks() ?? works
}

/**
 * The work named `name` (made when new) gets `source`, its page on a site, among the ones checked for
 * new chapters: the page a range of its chapters was taken from. It goes first, so it stays when the
 * work already has as many as it can.
 */
/** The work gets `source`, its page on a site, unless it already has one there (or as many as it can). */
export function addWorkSourceTo(workId: string, source: string): void {
  const host = (u: string) => {
    try {
      return new URL(u).hostname.replace(/^www\./, '')
    } catch {
      return ''
    }
  }
  const works = listWorks()
  const work = works.find((w) => w.id === workId)
  if (!work || (work.sources ?? []).some((s) => host(s) === host(source)) || (work.sources ?? []).length >= MAX_SOURCES) return
  saveWorks(works.map((w) => (w.id === workId ? { ...w, sources: [...(w.sources ?? []), source] } : w)))
  mergeDuplicateWorks()
}

/** The site moved a work to another address: works that had the old one get the new one in its place. */
export function replaceWorkSource(old: string, moved: string): boolean {
  let changed = false
  const works = listWorks().map((w) => {
    if (!w.sources?.includes(old)) return w
    changed = true
    return { ...w, sources: w.sources.filter((s) => s !== moved).map((s) => (s === old ? moved : s)) }
  })
  if (changed) saveWorks(works)
  return changed
}

export function addWorkSource(name: string, source: string): void {
  const workId = indexWork(name)
  saveWorks(
    listWorks().map((w) =>
      w.id === workId && !w.sources?.includes(source) ? { ...w, sources: [source, ...(w.sources ?? [])].slice(0, MAX_SOURCES) } : w
    )
  )
  mergeDuplicateWorks()
}

/** Puts the work on a reading list (null: none) or among the favorites. */
export function setWorkShelf(workId: string, patch: { shelf?: Shelf | null; favorite?: boolean }): Work[] {
  const works = listWorks().map((w) => {
    if (w.id !== workId) return w
    const { shelf: _shelf, favorite: _favorite, ...rest } = w
    const shelf = patch.shelf === undefined ? w.shelf : patch.shelf
    const favorite = patch.favorite === undefined ? w.favorite : patch.favorite
    return { ...rest, ...(shelf && { shelf }), ...(favorite && { favorite }) }
  })
  saveWorks(works)
  return works
}

/** What happens to the work's new chapters besides the notice (null: only the notice). */
/** Whether the work's numbers are chapters or volumes (a light novel translated a volume at a time). */
export function setWorkUnit(workId: string, unit: WorkUnit): Work[] {
  const works = listWorks().map((w) => {
    if (w.id !== workId) return w
    const { unit: _unit, ...rest } = w
    return { ...rest, ...(unit === 'volume' && { unit }) }
  })
  saveWorks(works)
  return works
}

export function setWorkAuto(workId: string, auto: 'translate' | 'download' | null): Work[] {
  const works = listWorks().map((w) => {
    if (w.id !== workId) return w
    const { auto: _auto, ...rest } = w
    return { ...rest, ...(auto && { auto }) }
  })
  saveWorks(works)
  return works
}

/** A work waiting to be read ("Quero ler", "Pausado") that is being read again goes back to "Lendo". */
export function startedReading(workId: string): void {
  const work = listWorks().find((w) => w.id === workId)
  if (work?.shelf === 'plan' || work?.shelf === 'paused') setWorkShelf(workId, { shelf: 'reading' })
}

/** The work's pages on sites, checked for new chapters (shared/updates.ts). */
export function saveWorkSources(workId: string, sources: string[]): void {
  saveWorks(listWorks().map((w) => (w.id === workId ? { ...w, sources } : w)))
  mergeDuplicateWorks()
}

/**
 * Works saved twice (the same kind, a page on a site in common: the same MangaDex title, the same
 * address) become one: the one on a list or a favorite takes the other's chapters, names, pages and
 * readings, else the oldest. Null when there were none.
 */
export function mergeDuplicateWorks(): Work[] | null {
  let merged: Work[] | null = null
  // Each merge changes the list: look again until no two share a page.
  for (let round = 0; round < 50; round++) {
    const works = listWorks()
    const listed = (w: Work): number => (w.shelf || w.favorite ? 1 : 0)
    const ranked = [...works].sort((a, b) => listed(b) - listed(a) || (a.createdAt ?? 0) - (b.createdAt ?? 0))
    const owner = new Map<string, Work>()
    let pair: [Work, Work] | null = null
    for (const w of ranked) {
      for (const key of (w.sources ?? []).map((s) => `${formatOf(w)}|${sourceKey(s)}`)) {
        const into = owner.get(key)
        if (into && into.id !== w.id) {
          pair = [into, w]
          break
        }
        owner.set(key, w)
      }
      if (pair) break
    }
    if (!pair) return merged
    merged = mergeWorks(pair[0].id, pair[1].id)
  }
  return merged
}

/** Moves every chapter of `fromId` into `intoId`, which also takes all its names (and sites). */
export function mergeWorks(intoId: string, fromId: string): Work[] {
  if (intoId === fromId) return listWorks()
  for (const entry of listLibrary()) if (entry.workId === fromId) writeMeta({ ...readMeta(entry.id), workId: intoId })
  const works = listWorks()
  const from = works.find((w) => w.id === fromId)
  const merged = works
    .filter((w) => w.id !== fromId)
    .map((w) => {
      if (w.id !== intoId || !from) return w
      const sources = [...new Set([...(w.sources ?? []), ...(from.sources ?? [])])].slice(0, MAX_SOURCES)
      return {
        ...from.names.reduce(withName, w),
        ...(sources.length && { sources }),
        // What the other had and this one not: its list, being a favorite.
        ...(!w.shelf && from.shelf && { shelf: from.shelf }),
        ...(!w.favorite && from.favorite && { favorite: true })
      }
    })
  saveWorks(merged)
  moveReading(fromId, intoId)
  const cover = readWorkCover(fromId)
  if (cover && !hasWorkCover(intoId)) saveWorkCover(intoId, cover)
  return merged
}

/**
 * Puts a chapter in another work, or in a new one named `newName`; the work it goes to learns the name
 * the chapter was found under, so the next chapter with that name lands there by itself.
 */
export function moveToWork(entryId: string, target: { workId: string } | { newName: string }): Work[] {
  const meta = readMeta(entryId)
  const found = parseChapterName(meta.fileName, meta.source).work
  let works = listWorks()
  let workId: string
  if ('workId' in target) {
    workId = target.workId
  } else {
    const work: Work = { id: randomUUID(), names: [target.newName.trim() || found], createdAt: Date.now() }
    works = [...works, work]
    workId = work.id
  }
  // The name now points at the work it was moved to, not the one it was wrongly put in (a novel of
  // the same name keeps it: library chapters are comics).
  const key = normalizeName(found)
  works = works.map((w) =>
    w.id === workId
      ? withName(w, found)
      : formatOf(w) === 'novel'
        ? w
        : { ...w, names: w.names.filter((n) => normalizeName(n) !== key || w.names.length === 1) }
  )
  saveWorks(works)
  writeMeta({ ...meta, workId })
  return works
}

export async function readLibraryPdf(id: string, which: 'original' | 'translated'): Promise<Uint8Array> {
  return new Uint8Array(await readFile(join(entryDir(id), `${which}.pdf`)))
}

/** The chapter's cover (JPEG), or null when it has none. */
export function readCover(id: string): Buffer | null {
  const path = join(entryDir(id), 'cover.jpg')
  return existsSync(path) ? readFileSync(path) : null
}

export function deleteFromLibrary(id: string): void {
  rmSync(entryDir(id), { recursive: true, force: true })
}

/** The work gone for good: its chapters, where it was left, its cover and the work itself. */
export function deleteWork(workId: string): Work[] {
  for (const entry of listLibrary()) if (entry.workId === workId) deleteFromLibrary(entry.id)
  forgetReading(workId, null)
  rmSync(join(root(), 'work-covers', `${workId}.jpg`), { force: true })
  const works = listWorks().filter((w) => w.id !== workId)
  saveWorks(works)
  return works
}

function hostOf(url: string | undefined): string {
  try {
    return url ? new URL(url).hostname.replace(/^www\./, '') : ''
  } catch {
    return ''
  }
}
