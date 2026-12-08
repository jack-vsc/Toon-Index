import type {
  AiMonitorStatus,
  AiStopTarget,
  ApiProfile,
  EvalConfig,
  GpuStatus,
  LibraryEntry,
  ModelOption,
  PublicSettings,
  SaveLibraryInput,
  SaveSettingsInput,
  TextBlock,
  TranslateOptions,
  TextRequest,
  TranslateRequest,
  VisionDetection,
  WebChapter,
  WebChapterProgress,
  LocalAiEngine,
  LocalAiProgress,
  LocalAiState
} from '../shared/types'
import type { DevicesStatus, PairingCode } from '../shared/devices'
import type { HistoryWork, ReadingRecord } from '../shared/reading'
import type { RemoteJob, RemoteQueue } from '../shared/remoteJobs'
import type { StorageArea, StorageUsage } from '../shared/storage'
import type { CloudStatus } from '../shared/cloud'
import type { ChapterLink, UpdatesStatus } from '../shared/updates'
import type { CatalogMatch, CatalogResult, CatalogSite } from '../shared/catalog'
import type { Shelf, Work } from '../shared/works'

export interface MangaApi {
  /** Kept on in the background (opens with Windows, closing hides it), for the phone to reach the PC. */
  background: {
    get(): Promise<boolean>
    set(enabled: boolean): Promise<boolean>
    /** The window was closed and hid (the app goes on in the background). */
    onHidden(callback: () => void): () => void
    /** "Pausar a tradução e liberar a GPU" in the icon's menu. */
    onFreeGpu(callback: () => void): () => void
  }
  /** The app's own translation model: llama.cpp's server and Gemma models, downloaded once. */
  localAi: {
    state(): Promise<LocalAiState>
    installEngine(engine: LocalAiEngine): Promise<void>
    /** fromOllama: Ollama's copy of the model, nothing downloaded. */
    installModel(id: string, fromOllama: boolean): Promise<void>
    remove(id: string): Promise<void>
    cancel(): Promise<void>
    onProgress(callback: (progress: LocalAiProgress | null) => void): () => void
  }
  /** The works and readings as a JSON file, the same the phone exports and restores. Null: cancelled. */
  data: {
    export(): Promise<{ path: string; works: number; chapters: number } | null>
    import(): Promise<{ works: number; chapters: number } | null>
    /** Opens the file with the sites' accounts (site-logins.env), made empty when there is none. */
    logins(): Promise<string>
  }
  getSettings(): Promise<PublicSettings>
  saveSettings(input: SaveSettingsInput): Promise<PublicSettings>
  /** The settings were changed from the phone; returns a function that stops listening. */
  onSettingsChanged(callback: () => void): () => void
  /** `apiKey` is a key typed but not saved yet; the saved one is used otherwise. */
  listModels(profile: ApiProfile, apiKey?: string): Promise<{ models: ModelOption[]; suggested: string }>
  /** Sends a tiny request with an image; rejects with the reason when the API or model can't be used. */
  testApi(profile: ApiProfile, apiKey?: string): Promise<{ ms: number }>
  /** Returns one list of blocks per image in the request. */
  translate(req: TranslateRequest): Promise<TextBlock[][]>
  /** A novel's paragraphs (read from the PDF's text), translated one for one. */
  translateText(req: TextRequest): Promise<string[]>
  /** Pretrained manga models (text + speech bubbles, LaMa inpainting) run by the Python vision server. */
  vision: {
    detect(image: Uint8Array): Promise<VisionDetection>
    /** `mask` is a PNG, white where the page is repainted; returns the page as PNG. */
    inpaint(image: Uint8Array, mask: Uint8Array): Promise<Uint8Array>
  }
  /** Chapters read from a link to a site's reader page. */
  web: {
    chapter(url: string): Promise<WebChapter>
    cancel(): Promise<void>
    /** A window of the site for the person to sign in; resolves when they close it. */
    login(url: string): Promise<void>
    /** Returns a function that stops listening. */
    onProgress(callback: (p: WebChapterProgress) => void): () => void
  }
  /** Local AIs and the GPU they use; asking for the status keeps a background sampler running a while. */
  ai: {
    status(): Promise<AiMonitorStatus>
    /** The GPU's totals only (quick); null without an NVIDIA GPU. */
    gpu(): Promise<GpuStatus | null>
    stop(target: AiStopTarget): Promise<void>
  }
  /** Aborts running requests (all of them when no ids are given). */
  cancelTranslations(requestIds?: string[]): Promise<void>
  /** Translated pages kept as only what changed on them, to put a page translated before back without the AI. */
  /** How much of the disk the app takes, and clearing it. */
  storage: {
    usage(): Promise<StorageUsage>
    /** Clears what is made again when needed. */
    clear(area: StorageArea): Promise<StorageUsage>
    /** Deletes every chapter of a work on this PC (readings and translation layers stay). */
    deleteWork(workId: string): Promise<StorageUsage>
  }
  layers: {
    /** The layer saved for this page key (JSON), or null. */
    get(key: string): Promise<string | null>
    save(key: string, layer: string): Promise<void>
  }
  savePdf(bytes: Uint8Array, suggestedName: string): Promise<string | null>
  showFile(path: string): Promise<void>
  library: {
    list(): Promise<LibraryEntry[]>
    save(input: SaveLibraryInput): Promise<LibraryEntry>
    pdf(id: string, which: 'original' | 'translated'): Promise<Uint8Array>
    remove(id: string): Promise<void>
  }
  /** Works (titles) the library's chapters are grouped by, each with every name it is known by. */
  works: {
    list(): Promise<Work[]>
    setNames(workId: string, names: string[]): Promise<Work[]>
    /** Moves every chapter of `fromId` into `intoId`, which also takes its names. */
    merge(intoId: string, fromId: string): Promise<Work[]>
    /** Puts the work on a reading list (null: none) or among the favorites. */
    setShelf(workId: string, patch: { shelf?: Shelf | null; favorite?: boolean }): Promise<Work[]>
    /** What happens to the work's new chapters besides the notice: translated, downloaded, or nothing (null). */
    setAuto(workId: string, auto: 'translate' | 'download' | null): Promise<Work[]>
    /** Whether the work's numbers are chapters or volumes. */
    setUnit(workId: string, unit: 'chapter' | 'volume'): Promise<Work[]>
    /** The work gone for good, with its chapters and where it was left. */
    delete(workId: string): Promise<Work[]>
    move(entryId: string, target: { workId: string } | { newName: string }): Promise<Work[]>
    /** By work id, the covers found on the catalog sites (data URLs). */
    covers(): Promise<Record<string, string>>
    /** Every chapter of a work on MangaDex or mgeko, or on any site from its page's link ('link'), in order. */
    /** The chapters, and the work's name as its page gives it. */
    chapters(match: { site: CatalogSite | 'link'; url: string }): Promise<{ title: string | null; chapters: ChapterLink[]; language?: string | null }>
    /** Looks a name up on MangaDex, mgeko and comix. */
    /** With `own`, the person's own sites in Portuguese too. */
    search(query: string, own?: boolean): Promise<CatalogResult[]>
    /** Takes the chosen matches' names, pages and cover into the work. */
    link(workId: string, matches: CatalogMatch[]): Promise<Work[]>
    /** Brings the work's cover, name, synopsis, tags and status up to date from MangaDex or its page on a site. */
    /** `name`: look the work up on MangaDex by this name instead of the automatic way. */
    refresh(workId: string, name?: string): Promise<Work[]>
  }
  /** Phones paired with the app (the Android app reaches it on the home network or Tailscale). */
  /** Sync over the internet through the person's Firebase project. */
  cloud: {
    status(): Promise<CloudStatus>
    /** The console's firebaseConfig block, pasted as it is, and the Android app's id. */
    set(pasted: string, androidAppId: string): Promise<CloudStatus>
    forget(): Promise<CloudStatus>
    /** The service account key's JSON, pasted as it is, for the notifications; null forgets it. */
    setPushKey(pasted: string | null): Promise<CloudStatus>
    /** A test notification on the phones; false when none got it. */
    testPush(): Promise<boolean>
  }
  devices: {
    status(): Promise<DevicesStatus>
    /** Turns answering phones on the network on or off. */
    enable(enabled: boolean): Promise<DevicesStatus>
    /** A new pairing code (and its QR code), good for ten minutes. */
    pairing(): Promise<PairingCode>
    revoke(id: string): Promise<DevicesStatus>
  }
  /** New chapters on the works' sites, checked every couple of hours. */
  updates: {
    status(): Promise<UpdatesStatus>
    /** Checks every work's sites now; resolves when done. */
    check(): Promise<void>
    /** The work's pages on sites (up to three) to check. */
    setSources(workId: string, sources: string[]): Promise<void>
    /** Phone notifications through ntfy: on (with a new private topic) or off. */
    setNtfy(enabled: boolean): Promise<UpdatesStatus>
    /** Returns a function that stops listening. */
    onChanged(callback: () => void): () => void
  }
  /** Chapters the phone asked this PC to translate. */
  remote: {
    list(): Promise<RemoteJob[]>
    /** The next queued job, now marked running, with the PDF the phone sent (null for a link). */
    take(): Promise<{ job: RemoteJob; pdf: Uint8Array | null } | null>
    update(id: string, patch: Partial<Pick<RemoteJob, 'status' | 'message' | 'entryId' | 'progress'>>): Promise<void>
    /** Every job, and whether the queue is paused. */
    queue(): Promise<RemoteQueue>
    /** Pauses (nothing new starts) or resumes the queue. */
    pause(paused: boolean): Promise<RemoteQueue>
    /** Queues a range of a work's chapters, to translate (or only download) in order. */
    /** `source`: the work's page the chapters came from, added to the work's sites. */
    batch(work: string, site: string, chapters: ChapterLink[], download: boolean, source?: string, options?: Partial<TranslateOptions>): Promise<RemoteQueue>
    /** Takes the queued chapters of those ranges off the queue. */
    clearBatch(): Promise<RemoteQueue>
    /** The ranges' chapters that failed (all, or these) go back to the queue, ahead of later chapters. */
    retryBatch(ids?: string[]): Promise<RemoteQueue>
    /** The queued requests run in this order (the ones left out after them). */
    reorder(ids: string[]): Promise<RemoteQueue>
    /** Every work's queued chapters back in the order of their numbers. */
    sort(): Promise<RemoteQueue>
    /** Every queued request translated with these options; null: with the PC's settings again. */
    setOptions(options: Partial<TranslateOptions> | null): Promise<RemoteQueue>
    /** Takes one queued request off the queue. */
    cancel(id: string): Promise<RemoteQueue>
    /** PDFs chosen on this PC, queued in this order, translated with these options over the PC's. */
    addPdfs(files: { name: string; bytes: Uint8Array }[], options?: Partial<TranslateOptions>): Promise<RemoteQueue>
    /** Returns a function that stops listening. */
    onChanged(callback: () => void): () => void
  }
  /** Where each work was left: chapters read in the browser (extension), the history, or the app. */
  reading: {
    list(): Promise<ReadingRecord[]>
    /** A library chapter read to its last page. */
    finished(entryId: string): Promise<void>
    /** How far into a library chapter the reader is (0 to 1). */
    progress(entryId: string, progress: number): Promise<void>
    /** Marks chapters read by hand (read on the phone, say): one, or a run of them. */
    mark(workId: string, chapters: number | number[]): Promise<void>
    /** Marks chapters unread (forgets their reading), or the whole work's reading when null. */
    forget(workId: string, chapters: number | number[] | null): Promise<void>
    scanHistory(): Promise<{ works: HistoryWork[]; problems: string[] }>
    /** Returns how many chapters were imported. */
    importHistory(works: HistoryWork[]): Promise<number>
    /** Opens the browser extension's folder. */
    openExtension(): Promise<string>
    /** Returns a function that stops listening. */
    onChanged(callback: () => void): () => void
  }
  /** Developer evaluation runs; `config` resolves to null in normal use. */
  evaluation: {
    config(): Promise<EvalConfig | null>
    read(path: string): Promise<Uint8Array>
    write(name: string, data: Uint8Array | string): Promise<void>
    log(message: string): Promise<void>
    /** A library chapter read again into the training dataset (MI_REPLAY_LIBRARY). */
    replayed(id: string): Promise<void>
    done(): Promise<void>
  }
}

declare global {
  interface Window {
    api: MangaApi
  }
}
