'use client'

import * as React from 'react'
import { Trash2 } from 'lucide-react'
import { toast } from 'sonner'
import { Button } from '@/components/ui/button'
import { useT } from '@/lib/i18n'

export function InlineDelete({ onDelete }: { onDelete: () => Promise<void> }) {
  const t = useT()
  const [confirming, setConfirming] = React.useState(false)
  const [pending, setPending] = React.useState(false)
  const cancelRef = React.useRef<HTMLButtonElement>(null)

  React.useEffect(() => {
    if (confirming) cancelRef.current?.focus()
  }, [confirming])

  async function remove() {
    setPending(true)
    try {
      await onDelete()
      setConfirming(false)
    } catch {
      toast.error(t('viewer.deleteFailed'))
    } finally {
      setPending(false)
    }
  }

  return (
    <div className="ml-auto flex shrink-0 items-center gap-1" onKeyDown={(event) => {
      if (event.key === 'Escape' && confirming && !pending) {
        event.stopPropagation()
        setConfirming(false)
      }
    }}>
      {confirming ? (
        <>
          <span className="px-1 text-sm font-medium">{t('viewer.deleteSure')}</span>
          <Button ref={cancelRef} variant="ghost" size="sm" disabled={pending} onClick={() => setConfirming(false)}>
            {t('viewer.cancel')}
          </Button>
          <Button variant="destructive" size="sm" disabled={pending} onClick={remove}>
            {t('viewer.delete')}
          </Button>
        </>
      ) : (
        <Button variant="ghost" size="sm" className="text-destructive hover:text-destructive" onClick={() => setConfirming(true)}>
          <Trash2 data-icon="inline-start" />
          {t('viewer.delete')}
        </Button>
      )}
    </div>
  )
}
