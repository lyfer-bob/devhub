-- Every sync stamps notion_sources.synced_at, which changes no task: only a new schema counts,
-- so the dashboard keeps its parsed board between syncs that brought nothing.
DROP TRIGGER IF EXISTS board_gen_sources_u;
CREATE TRIGGER board_gen_sources_u AFTER UPDATE OF schema ON notion_sources
  WHEN old.schema IS NOT new.schema BEGIN UPDATE board_gen SET n = n + 1; END;
