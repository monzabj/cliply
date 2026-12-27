'use client'

import * as React from 'react'
import { MonitorPlay, Plus, RefreshCcw, Trash2, TriangleAlert } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { Input } from '@/components/ui/input'
import { Kbd } from '@/components/ui/kbd'
import { cn } from '@/lib/utils'
import { useClipper } from '@/lib/clipper/provider'
import { formatDuration } from '@/lib/clipper/hotkeys'
import { MAX_SESSIONS, type SessionConfig } from '@/lib/clipper/types'
import { useT } from '@/lib/i18n'

/**
 * Sources on Wayland. The desktop decides what can be shared, so there is no
 * list of screens and windows here: every source is whatever its dialog returned.
 */
export function PortalSources() {
  const { settings, addPortalSource, status } = useClipper()
  const t = useT()
  const [adding, setAdding] = React.useState(false)
  const sources = settings.sessions.filter((s) => s.source)
  const full = sources.length >= MAX_SESSIONS

  async function add() {
    setAdding(true)
    try {
      await addPortalSource()
    } finally {
      setAdding(false)
    }
  }

  return (
    <div className="scroll-y flex-1">
      <section className="mx-auto flex w-full max-w-5xl flex-col gap-4 p-6">
        <div className="flex items-end justify-between gap-4">
          <div>
            <h2 className="text-base font-semibold tracking-tight">{t('capture.sources')}</h2>
            <p className="mt-0.5 text-sm text-muted-foreground">{t('capture.sourcesDesc')}</p>
          </div>
          <Button size="sm" onClick={add} disabled={adding || full || status === 'starting'}>
            <Plus data-icon="inline-start" />
            {t('capture.addSource')}
          </Button>
        </div>

        {sources.length === 0 ? (
          <button
            type="button"
            onClick={add}
            disabled={adding}
            className="flex flex-col items-center gap-2 rounded-xl border border-dashed p-10 text-sm text-muted-foreground transition-colors hover:border-foreground/30 hover:text-foreground"
          >
            <MonitorPlay className="size-7" aria-hidden />
            {t('capture.noPortalSources')}
          </button>
        ) : (
          <div className="grid gap-4 sm:grid-cols-2">
            {sources.map((config) => (
              <PortalSource key={config.id} config={config} />
            ))}
          </div>
        )}
        {full && <p className="text-xs text-muted-foreground">{t('capture.sourceLimit', { n: MAX_SESSIONS })}</p>}
      </section>
    </div>
  )
}

function PortalSource({ config }: { config: SessionConfig }) {
  const { api, settings, sessions, previewStreamFor, armSession, disarmSession, removeSession, updateSession } = useClipper()
  const t = useT()
  const video = React.useRef<HTMLVideoElement>(null)
  const [name, setName] = React.useState(config.name)
  React.useEffect(() => setName(config.name), [config.name])

  const view = sessions.find((s) => s.id === config.id)
  const armed = view?.status === 'armed' || view?.status === 'saving'
  const starting = view?.status === 'starting'
  const stream = previewStreamFor(config.id)
  const hotkey = settings.hotkeys.find((h) => h.action === 'clip' && (h.sessionId === config.id || h.sessionId === null))

  React.useEffect(() => {
    const el = video.current
    if (!el) return
    el.srcObject = stream
    if (stream) void el.play().catch(() => {})
  }, [stream, armed])

  function rename() {
    const clean = name.trim().slice(0, 60)
    if (clean && clean !== config.name) updateSession(config.id, { name: clean, source: { ...config.source!, name: clean } })
    else setName(config.name)
  }

  async function change() {
    disarmSession(config.id)
    await api?.forgetSource(config.source!.id)
    void armSession(config.id)
  }

  function remove() {
    if (settings.sessions.length > 1) return removeSession(config.id)
    // One empty slot always stays for the next source.
    disarmSession(config.id)
    updateSession(config.id, { source: null })
  }

  return (
    <div
      data-portal-source={config.id}
      className={cn('flex flex-col overflow-hidden rounded-xl border bg-surface', armed ? 'border-signal/60 rec-glow' : 'border-foreground/20')}
    >
      <div className="relative aspect-video overflow-hidden tile-empty">
        {armed && stream ? (
          <video ref={video} muted playsInline className="size-full object-contain" />
        ) : (
          <div className="flex size-full items-center justify-center text-muted-foreground">
            <MonitorPlay className="size-7" aria-hidden />
          </div>
        )}
        {armed && (
          <span className="absolute left-2.5 top-2.5 flex items-center gap-1.5 rounded-md bg-background/85 px-2 py-1 font-mono text-[10px] font-medium uppercase tracking-wider backdrop-blur">
            <span className="size-1.5 rounded-full bg-signal pulse-signal" aria-hidden />
            rec
          </span>
        )}
      </div>

      <div className="flex flex-col gap-3 p-3">
        <div className="flex items-center gap-2">
          <Input
            aria-label={t('capture.sourceLabel')}
            value={name}
            maxLength={60}
            onChange={(e) => setName(e.target.value)}
            onBlur={rename}
            onKeyDown={(e) => {
              if (e.key === 'Enter') e.currentTarget.blur()
            }}
            className="h-8 min-w-0 flex-1 border-transparent bg-transparent px-1.5 font-medium hover:border-border"
          />
          {armed && view && (
            <span className="shrink-0 font-mono text-[10px] text-muted-foreground">
              {Math.floor(view.bufferedSeconds)}s · {(view.bufferedBytes / 1048576).toFixed(0)} MB
            </span>
          )}
          <Button variant="ghost" size="icon-sm" onClick={remove} aria-label={t('capture.removeSource', { name: config.name })} className="text-muted-foreground hover:text-destructive">
            <Trash2 />
          </Button>
        </div>

        {view?.error && !armed && (
          <p className="flex items-center gap-1.5 text-xs text-destructive">
            <TriangleAlert className="size-3.5 shrink-0" aria-hidden />
            {view.error}
          </p>
        )}

        <div className="flex items-center gap-2">
          <Button
            size="sm"
            variant={armed ? 'outline' : 'secondary'}
            className="flex-1"
            disabled={starting}
            onClick={() => (armed ? disarmSession(config.id) : void armSession(config.id))}
          >
            {starting ? t('capture.starting') : armed ? t('capture.disarmSession') : t('capture.armSession')}
          </Button>
          {!starting && (
            <Button size="sm" variant="outline" onClick={() => void change()}>
              <RefreshCcw data-icon="inline-start" />
              {t('capture.changeSource')}
            </Button>
          )}
          {hotkey?.accelerator && (
            <span className="flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground">
              <Kbd>{hotkey.accelerator}</Kbd>
              {formatDuration(hotkey.durationSec)}
            </span>
          )}
        </div>

        <label className="flex cursor-pointer items-center justify-between gap-2 text-xs text-muted-foreground">
          {t('capture.autoArm')}
          <Switch size="sm" checked={config.autoArm} onCheckedChange={(autoArm) => updateSession(config.id, { autoArm })} />
        </label>
      </div>
    </div>
  )
}
