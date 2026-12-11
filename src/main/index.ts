import { app, BrowserWindow, dialog, ipcMain, shell } from 'electron'
import { existsSync, rmSync } from 'node:fs'
import { readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import type { AiStopTarget, ApiProfile, LocalAiEngine, SaveLibraryInput, SaveSettingsInput, TextRequest, TranslateRequest } from '../shared/types'
import { aiStatus, gpuTotals, stopAi, stopMonitor } from './aiMonitor'
import { registerEvalIpc } from './evaluate'
import { snapshotRequested, takeSnapshot } from './snapshot'
import {
  announceDone,
  applyBackground,
  backgroundEnabled,
  keepInBackground,
  refreshTray,
  setBackgroundEnabled,
  singleInstance,
  startedHidden
} from './background'
import { exportData, mergeData } from './dataSync'
import { cancelLocalDownload, installEngine, installModel, localAiState, removeModel, watchProgress } from './localAi'
import { ensureLoginsFile } from './siteLogins'
import { cancelWebChapter, fetchWebChapter, openSiteLogin } from './webChapter'
import { deleteWork,
  addWorkSource,
  deleteFromLibrary,
  listLibrary,
  listWorks,
  mergeDuplicateWorks,
  mergeWorks,
  moveToWork,
  readLibraryPdf,
  saveToLibrary,
  setWorkNames,
  setWorkAuto,
  setWorkUnit,
  setWorkShelf,
  workCovers
} from './library'
import type { CatalogMatch, CatalogSite } from '../shared/catalog'
import type { Shelf } from '../shared/works'
import { chapterList, linkWork, refreshWork, searchCatalogToChoose } from './catalog'
import type { ChapterLink } from '../shared/updates'
import type { HistoryWork } from '../shared/reading'
import { finishedInApp, forgetReading, importHistory, listReading, markRead, onReadingChanged, readInApp, scanHistory } from './reading'
import { devicesStatus, newPairingCode, revokeDevice, setPhonesEnabled } from './devices'
import type { RemoteJob } from '../shared/remoteJobs'
import {
  addBatch,
  cancelRemoteJob,
  cleanOptions,
  clearBatch,
  setQueueOptions,
  retryBatch,
  listRemoteJobs,
  onRemoteJobsChanged,
  pauseRemoteJobs,
  remoteQueue,
  reorderQueue,
  requeueInterrupted,
  sortQueue,
  takeRemoteJob,
  addPdfJob,
  updateRemoteJob
} from './remoteJobs'
import { checkNow, onUpdatesChanged, setNtfy, setWorkSources, startUpdates, stopUpdates, updatesStatus } from './updates'
import { READING_PORT, restartReadingServer, startReadingServer, stopReadingServer } from './readingServer'
import { readLayer, saveLayer } from './layers'
import { cloudStatus, forgetCloud, publishSoon, sendPush, setCloudConfig, setPushKey, startCloud } from './cloud'
import { clearArea, deleteWorkChapters, storageUsage } from './storage'
import type { StorageArea } from '../shared/storage'
import { getPublicSettings, onSettingsChangedElsewhere, saveSettings } from './settings'
import { cancelTranslations, listModels, testApi, translate, translateText } from './translate'
import { releaseVisionWhenIdle, detect as visionDetect, inpaint as visionInpaint, stopVision } from './vision'

let mainWindow: BrowserWindow | null = null

function createWindow(): void {
  const windowIcon = join(app.getAppPath(), 'build', 'icon.png')
  const win = new BrowserWindow({
    width: 1280,
    height: 860,
    minWidth: 900,
    minHeight: 600,
    title: 'Toon Index',
    // The app's own icon in the taskbar (the desktop shortcut runs Electron itself).
    ...(existsSync(windowIcon) && { icon: windowIcon }),
    backgroundColor: '#14151a',
    show: !snapshotRequested() && !startedHidden,
    autoHideMenuBar: true,
    webPreferences: {
      preload: join(__dirname, '../preload/index.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      // Translation keeps running while the window is minimized or hidden.
      backgroundThrottling: false
    }
  })
  mainWindow = win


  win.webContents.setWindowOpenHandler(({ url }) => {
    shell.openExternal(url)
    return { action: 'deny' }
  })

  keepInBackground(win)
  if (snapshotRequested()) takeSnapshot(win)
  if (process.env.ELECTRON_RENDERER_URL) {
    win.loadURL(process.env.ELECTRON_RENDERER_URL)
  } else {
    win.loadFile(join(__dirname, '../renderer/index.html'))
  }
}

function extensionDir(): string {
  return app.isPackaged ? join(process.resourcesPath, 'extension') : join(app.getAppPath(), 'extension')
}

function registerIpc(): void {
  ipcMain.handle('settings:get', () => getPublicSettings())
  ipcMain.handle('background:get', () => backgroundEnabled())
  ipcMain.handle('background:set', (_e, enabled: boolean) => setBackgroundEnabled(enabled, mainWindow))

  ipcMain.handle('settings:save', (_e, input: SaveSettingsInput) => saveSettings(input))

  ipcMain.handle('models:list', (_e, profile: ApiProfile, apiKey?: string) => listModels(profile, apiKey))
  ipcMain.handle('api:test', (_e, profile: ApiProfile, apiKey?: string) => testApi(profile, apiKey))

  ipcMain.handle('translate', (_e, req: TranslateRequest) => translate(req))
  ipcMain.handle('translate:text', (_e, req: TextRequest) => translateText(req))
  ipcMain.handle('vision:detect', (_e, image: Uint8Array) => visionDetect(image))
  ipcMain.handle('vision:inpaint', (_e, image: Uint8Array, mask: Uint8Array) => visionInpaint(image, mask))
  ipcMain.handle('web:chapter', (e, url: string) => fetchWebChapter(url, e.sender))
  ipcMain.handle('web:cancel', () => cancelWebChapter())
  ipcMain.handle('web:login', (e, url: string) => openSiteLogin(url, BrowserWindow.fromWebContents(e.sender) ?? undefined))
  ipcMain.handle('ai:status', () => aiStatus())
  ipcMain.handle('ai:gpu', () => gpuTotals())
  ipcMain.handle('ai:stop', (_e, target: AiStopTarget) => stopAi(target))
  ipcMain.handle('translate:cancel', (_e, requestIds?: string[]) => cancelTranslations(requestIds))
  ipcMain.handle('layers:get', (_e, key: string) => readLayer(key))
  ipcMain.handle('layers:save', (_e, key: string, layer: string) => saveLayer(key, layer))
  ipcMain.handle('storage:usage', () => storageUsage())
  ipcMain.handle('storage:clear', (_e, area: StorageArea) => clearArea(area))
  ipcMain.handle('storage:delete-work', (_e, workId: string) => deleteWorkChapters(workId))

  ipcMain.handle('pdf:save', async (e, bytes: Uint8Array, suggestedName: string) => {
    const win = BrowserWindow.fromWebContents(e.sender)
    const options = {
      title: 'Salvar PDF traduzido',
      defaultPath: join(app.getPath('downloads'), suggestedName),
      filters: [{ name: 'PDF', extensions: ['pdf'] }]
    }
    const result = win ? await dialog.showSaveDialog(win, options) : await dialog.showSaveDialog(options)
    if (result.canceled || !result.filePath) return null
    await writeFile(result.filePath, bytes)
    return result.filePath
  })

  ipcMain.handle('shell:show-file', (_e, path: string) => shell.showItemInFolder(path))

  ipcMain.handle('localai:state', (e) => {
    watchProgress(e.sender)
    return localAiState()
  })
  ipcMain.handle('localai:engine', (_e, engine: LocalAiEngine) => installEngine(engine))
  ipcMain.handle('localai:model', (_e, id: string, fromOllama: boolean) => installModel(id, fromOllama))
  ipcMain.handle('localai:remove', (_e, id: string) => removeModel(id))
  ipcMain.handle('localai:cancel', () => cancelLocalDownload())

  // The works and readings as a file (the phone exports and restores the same one).
  ipcMain.handle('data:export', async (e) => {
    const win = BrowserWindow.fromWebContents(e.sender)
    const options = {
      title: 'Exportar os dados do Toon Index',
      defaultPath: join(app.getPath('documents'), `manga-index-${new Date().toISOString().slice(0, 10)}.json`),
      filters: [{ name: 'Backup do Toon Index', extensions: ['json'] }]
    }
    const result = win ? await dialog.showSaveDialog(win, options) : await dialog.showSaveDialog(options)
    if (result.canceled || !result.filePath) return null
    const data = exportData()
    await writeFile(result.filePath, JSON.stringify(data, null, 1))
    return { path: result.filePath, works: data.works.length, chapters: data.reading.length }
  })
  ipcMain.handle('data:import', async (e) => {
    const win = BrowserWindow.fromWebContents(e.sender)
    const options = {
      title: 'Restaurar um backup do Toon Index',
      properties: ['openFile' as const],
      filters: [{ name: 'Backup do Toon Index', extensions: ['json'] }]
    }
    const result = win ? await dialog.showOpenDialog(win, options) : await dialog.showOpenDialog(options)
    if (result.canceled || !result.filePaths[0]) return null
    const file = JSON.parse(await readFile(result.filePaths[0], 'utf8')) as { app?: unknown; works?: unknown; reading?: unknown }
    if (file.app !== 'manga-index') throw new Error('Esse arquivo não é um backup do Toon Index.')
    return mergeData(file)
  })

  ipcMain.handle('library:list', () => listLibrary())
  ipcMain.handle('library:save', (_e, input: SaveLibraryInput) => {
    const saved = saveToLibrary(input)
    publishSoon(5_000)
    return saved
  })
  ipcMain.handle('library:pdf', (_e, id: string, which: 'original' | 'translated') => readLibraryPdf(id, which))
  ipcMain.handle('library:delete', (_e, id: string) => deleteFromLibrary(id))
  ipcMain.handle('works:list', () => listWorks())
  ipcMain.handle('works:names', (_e, workId: string, names: string[]) => setWorkNames(workId, names, true))
  ipcMain.handle('works:merge', (_e, intoId: string, fromId: string) => mergeWorks(intoId, fromId))
  ipcMain.handle('works:shelf', (_e, workId: string, patch: { shelf?: Shelf | null; favorite?: boolean }) => setWorkShelf(workId, patch))
  ipcMain.handle('works:auto', (_e, workId: string, auto: 'translate' | 'download' | null) => setWorkAuto(workId, auto))
  ipcMain.handle('works:delete', (_e, workId: string) => deleteWork(workId))
  ipcMain.handle('works:unit', (_e, workId: string, unit: 'chapter' | 'volume') => setWorkUnit(workId, unit === 'volume' ? 'volume' : 'chapter'))
  ipcMain.handle('reading:list', () => listReading())
  ipcMain.handle('reading:finished', (_e, entryId: string) => finishedInApp(entryId))
  ipcMain.handle('reading:progress', (_e, entryId: string, progress: number) => readInApp(entryId, progress))
  ipcMain.handle('reading:mark', (_e, workId: string, chapters: number | number[]) => markRead(workId, chapters))
  ipcMain.handle('reading:forget', (_e, workId: string, chapters: number | number[] | null) => forgetReading(workId, chapters))
  ipcMain.handle('reading:scan-history', () => scanHistory())
  ipcMain.handle('reading:import-history', (_e, works: HistoryWork[]) => importHistory(works))
  // The extension is loaded unpacked from this folder (chrome://extensions → "Carregar sem compactação").
  ipcMain.handle('reading:extension', () => shell.openPath(extensionDir()))
  ipcMain.handle('data:logins', () => shell.openPath(ensureLoginsFile()))
  ipcMain.handle('devices:status', () => devicesStatus(READING_PORT))
  ipcMain.handle('cloud:status', () => cloudStatus())
  ipcMain.handle('cloud:set', (_e, pasted: string, androidAppId: string) => setCloudConfig(pasted, androidAppId))
  ipcMain.handle('cloud:forget', () => forgetCloud())
  ipcMain.handle('cloud:push-key', (_e, pasted: string | null) => setPushKey(pasted))
  ipcMain.handle('cloud:test-push', () =>
    sendPush('Teste do Toon Index', 'Assim chegam os capítulos novos. Tocar abre a obra.', { workId: '', url: '' })
  )
  ipcMain.handle('devices:enable', (_e, enabled: boolean) => {
    setPhonesEnabled(enabled)
    restartReadingServer()
    return devicesStatus(READING_PORT)
  })
  ipcMain.handle('devices:pairing', () => newPairingCode(READING_PORT))
  ipcMain.handle('devices:revoke', (_e, id: string) => {
    revokeDevice(id)
    return devicesStatus(READING_PORT)
  })
  ipcMain.handle('remote:list', () => listRemoteJobs())
  ipcMain.handle('remote:queue', () => remoteQueue())
  ipcMain.handle('remote:pause', (_e, paused: boolean) => pauseRemoteJobs(paused))
  ipcMain.handle('remote:batch', (_e, work: string, site: string, chapters: ChapterLink[], download: boolean, source?: string, options?: unknown) => {
    const queue = addBatch(work, site, chapters, download, 'PC', options ? cleanOptions(options) : null)
    if (source) addWorkSource(work, source)
    return queue
  })
  ipcMain.handle('remote:clear-batch', () => clearBatch())
  ipcMain.handle('remote:retry-batch', (_e, ids?: string[]) => retryBatch(ids))
  ipcMain.handle('remote:reorder', (_e, ids: string[]) => reorderQueue(ids))
  ipcMain.handle('remote:sort', () => sortQueue())
  ipcMain.handle('remote:options', (_e, options: unknown) => setQueueOptions(cleanOptions(options)))
  ipcMain.handle('remote:cancel', (_e, id: string) => (cancelRemoteJob(id), remoteQueue()))
  ipcMain.handle('remote:add-pdfs', (_e, files: { name: string; bytes: Uint8Array }[], options?: unknown) => {
    const chosen = cleanOptions(options)
    for (const file of files) addPdfJob(file.name, Buffer.from(file.bytes), 'PC', chosen)
    return remoteQueue()
  })
  ipcMain.handle('remote:take', () => takeRemoteJob())
  ipcMain.handle('remote:update', (_e, id: string, patch: Partial<Pick<RemoteJob, 'status' | 'message' | 'entryId' | 'progress'>>) =>
    updateRemoteJob(id, patch)
  )
  ipcMain.handle('updates:status', () => updatesStatus())
  ipcMain.handle('updates:check', () => checkNow())
  ipcMain.handle('updates:sources', (_e, workId: string, sources: string[]) => setWorkSources(workId, sources))
  ipcMain.handle('updates:ntfy', (_e, enabled: boolean) => setNtfy(enabled))
  ipcMain.handle('works:covers', () => workCovers())
  ipcMain.handle('works:chapters', (_e, match: { site: CatalogSite | 'link'; url: string }) => chapterList(match))
  ipcMain.handle('works:search', (_e, query: string, own?: boolean) => searchCatalogToChoose(query, own === true))
  ipcMain.handle('works:link', (_e, workId: string, matches: CatalogMatch[]) => linkWork(workId, matches))
  ipcMain.handle('works:refresh', (_e, workId: string, name?: string) => refreshWork(workId, name))
  ipcMain.handle('works:move', (_e, entryId: string, target: { workId: string } | { newName: string }) => moveToWork(entryId, target))
  registerEvalIpc()
}

// Test runs (MI_USER_DATA) keep settings, library and caches in another folder, away from the real ones.
if (process.env.MI_USER_DATA) app.setPath('userData', process.env.MI_USER_DATA)
// The app was called Manga Index: its data stays in that folder after the name changed.
else app.setPath('userData', join(app.getPath('appData'), 'Manga Index'))

// One copy at a time: opening it again (the desktop shortcut) shows the one already in the background.
// Opened in the background (by Windows at sign-in, or reopening the apps from before a restart): the
// Rust app is the main one and is the one that stays on for the phone; this version only opens when
// asked to, with its window.
const backgroundOnly = startedHidden && !process.env.MI_BACKGROUND_TEST
const primary = !backgroundOnly && singleInstance(() => mainWindow)
if (!primary) app.quit()

app.whenReady().then(() => {
  // Works saved twice (a page on a site in common) become one.
  try {
    mergeDuplicateWorks()
  } catch (err) {
    console.error('merge duplicate works', err)
  }
  // The file for the sites' accounts, ready for the person to fill in.
  ensureLoginsFile()
  if (!primary) return
  // Leftovers from requests interrupted by closing the app.
  rmSync(join(app.getPath('userData'), 'agent-runs'), { recursive: true, force: true })
  registerIpc()
  createWindow()
  startReadingServer()
  void startCloud(READING_PORT)
  onReadingChanged(() => publishSoon(5_000))
  onRemoteJobsChanged(() => publishSoon())
  onReadingChanged(() => mainWindow?.webContents.send('reading:changed'))
  requeueInterrupted()
  onRemoteJobsChanged(() => mainWindow?.webContents.send('remote:changed'))
  // The phone's chapters finished with the window hidden are announced in Windows.
  announceDone(listRemoteJobs(), mainWindow)
  onRemoteJobsChanged(() => announceDone(listRemoteJobs(), mainWindow))
  onRemoteJobsChanged(refreshTray)
  // In the background only the server for the phone stays on: the vision models leave once unused.
  releaseVisionWhenIdle(() => !(mainWindow?.isVisible() ?? false))
  applyBackground(mainWindow)
  onUpdatesChanged(() => mainWindow?.webContents.send('updates:changed'))
  onSettingsChangedElsewhere(() => mainWindow?.webContents.send('settings:changed'))
  startUpdates()
  app.on('activate', () => {
    if (mainWindow) {
      mainWindow.show()
    } else if (BrowserWindow.getAllWindows().length === 0) {
      createWindow()
    }
  })
})

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') app.quit()
})

// Also when quitting without closing the windows first (app.quit()): child processes outlive the app.
app.on('will-quit', () => {
  stopVision()
  stopMonitor()
  stopReadingServer()
  stopUpdates()
  cancelWebChapter()
})
