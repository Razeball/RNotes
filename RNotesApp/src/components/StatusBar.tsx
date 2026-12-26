import { useTranslation } from 'react-i18next';
import React from 'react';
import type { TextStats, TextUnit } from '../services/textStats';

interface StatusBarProps {
  /** Which of the two counts to show, chosen in Settings. */
  counter: TextUnit;
  total: TextStats;
  /** `null` when nothing is selected. */
  selected: TextStats | null;
  line: number;
  column: number;
  isSaved: boolean;
  typeSpeed?: number | null;
  showTypeSpeed?: boolean;
  pageCount?: number;
  zoomLevel?: number;
  onZoomReset?: () => void;
}

const StatusBar: React.FC<StatusBarProps> = ({ counter, total, selected, line, column, isSaved, typeSpeed, showTypeSpeed, pageCount, zoomLevel, onZoomReset }) => {
  const { t } = useTranslation();
  return (
    <div className="status-bar">
      <div className="status-item">
        {selected ? (
          <span className="status-value">
            {counter === 'words'
              ? t('{{selected}} of {{count}} words', { selected: selected.words, count: total.words })
              : t('{{selected}} of {{count}} characters', { selected: selected.characters, count: total.characters })}
          </span>
        ) : (
          <>
            <span className="status-label">{counter === 'words' ? t('Words:') : t('Characters:')}</span>
            <span className="status-value">{total[counter]}</span>
          </>
        )}
      </div>
      <div className="status-item">
        <span className="status-label">{t('Ln')}</span>
        <span className="status-value">{line}</span>
        <span className="status-label">, {t('Col')}</span>
        <span className="status-value">{column}</span>
      </div>
      {pageCount != null && (
        <div className="status-item">
          <span className="status-label">{t('Pages:')}</span>
          <span className="status-value">{pageCount}</span>
        </div>
      )}
      {showTypeSpeed && typeSpeed != null && (
        <div className="status-item">
          <span className="status-label">{t('Speed:')}</span>
          <span className="status-value">{typeSpeed} {t('WPM')}</span>
        </div>
      )}
      {zoomLevel != null && (
        <div className="status-item">
          <span
            className="status-zoom"
            title={t("Click to reset zoom")}
            style={{ cursor: 'pointer' }}
            onClick={onZoomReset}
          >
            {zoomLevel}%
          </span>
        </div>
      )}
      <div className="status-item">
        <span 
          className={`status-saved ${isSaved ? 'saved' : 'unsaved'}`}
          title={isSaved ? t("All changes saved") : t("Unsaved changes")}
        >
          {isSaved ? t('● Saved') : t('● Unsaved')}
        </span>
      </div>
    </div>
  );
};

export default StatusBar;
