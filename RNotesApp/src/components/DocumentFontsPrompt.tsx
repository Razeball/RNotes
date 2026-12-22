import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import Modal from './Modal'
import { useAlert } from './Notice'
import { cssFontFamily, dismissDocumentFonts, installDocumentFonts, usePendingDocumentFonts } from '../services/fonts'
import '../styles/FontManager.css'

/**
 * Asks whether to install the fonts an opened document carries. Either way the document already
 * renders in them and keeps them when it is saved again; installing only makes them available to
 * other documents and the toolbar.
 */
export default function DocumentFontsPrompt() {
  const { t } = useTranslation()
  const notify = useAlert()
  const pending = usePendingDocumentFonts()
  const [busy, setBusy] = useState(false)

  const install = async () => {
    setBusy(true)
    try {
      const report = await installDocumentFonts()
      if (report.skipped.length) {
        notify(`${t('These files are not fonts RNotes can read:')}\n${report.skipped.join('\n')}`, t('Some files were skipped'))
      }
    } catch (error) {
      notify(String(error), t('Could not add the fonts'))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal isOpen={pending.length > 0} onClose={dismissDocumentFonts} title={t('Fonts in this document')}>
      <div className="rn-fonts-confirm">
        <p>{t('This document uses fonts that are not installed in RNotes:')}</p>
        <ul className="rn-fonts-pending">
          {pending.map((name) => (
            <li key={name} style={{ fontFamily: cssFontFamily(name) }}>{name}</li>
          ))}
        </ul>
        <p>
          {t('They are used while RNotes is open and stay inside the document when you save it. Install them to use them in other documents too?')}
        </p>
        <div className="rn-fonts-buttons">
          <button onClick={dismissDocumentFonts} disabled={busy}>{t('Not now')}</button>
          <button className="rn-fonts-accept" onClick={() => void install()} disabled={busy} autoFocus>
            {busy ? t('Adding fonts…') : t('Install')}
          </button>
        </div>
      </div>
    </Modal>
  )
}
