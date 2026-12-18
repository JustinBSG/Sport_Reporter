-- Poll through six hours after kickoff or two hours after the last update, whichever is later.
CREATE INDEX IF NOT EXISTS idx_tracked_window_end
  ON tracked_matches (
    league_code,
    max(unixepoch(scheduled_start_utc, 'subsec') + 21600,
        coalesce(unixepoch(updated_at, 'subsec'), 0) + 7200)
  )
  WHERE status IN ('SCHEDULED', 'POSTPONED');

CREATE INDEX IF NOT EXISTS idx_tracked_live
  ON tracked_matches (league_code, scheduled_start_utc)
  WHERE status IN ('IN_PROGRESS', 'FINAL_PENDING');
