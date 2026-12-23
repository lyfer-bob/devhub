-- A counter bumped on every change to what the dashboard reads from Notion (pages, schemas,
-- task links, the task mapping and filter), so the parsed board can be cached in memory.
CREATE TABLE IF NOT EXISTS board_gen (id INTEGER PRIMARY KEY CHECK (id = 1), n INTEGER NOT NULL);
INSERT OR IGNORE INTO board_gen (id, n) VALUES (1, 0);
CREATE TRIGGER IF NOT EXISTS board_gen_pages_i AFTER INSERT ON notion_pages BEGIN UPDATE board_gen SET n = n + 1; END;
CREATE TRIGGER IF NOT EXISTS board_gen_pages_u AFTER UPDATE ON notion_pages BEGIN UPDATE board_gen SET n = n + 1; END;
CREATE TRIGGER IF NOT EXISTS board_gen_pages_d AFTER DELETE ON notion_pages BEGIN UPDATE board_gen SET n = n + 1; END;
CREATE TRIGGER IF NOT EXISTS board_gen_sources_i AFTER INSERT ON notion_sources BEGIN UPDATE board_gen SET n = n + 1; END;
CREATE TRIGGER IF NOT EXISTS board_gen_sources_u AFTER UPDATE ON notion_sources BEGIN UPDATE board_gen SET n = n + 1; END;
CREATE TRIGGER IF NOT EXISTS board_gen_sources_d AFTER DELETE ON notion_sources BEGIN UPDATE board_gen SET n = n + 1; END;
CREATE TRIGGER IF NOT EXISTS board_gen_links_i AFTER INSERT ON task_links BEGIN UPDATE board_gen SET n = n + 1; END;
CREATE TRIGGER IF NOT EXISTS board_gen_links_u AFTER UPDATE ON task_links BEGIN UPDATE board_gen SET n = n + 1; END;
CREATE TRIGGER IF NOT EXISTS board_gen_links_d AFTER DELETE ON task_links BEGIN UPDATE board_gen SET n = n + 1; END;
CREATE TRIGGER IF NOT EXISTS board_gen_settings_i AFTER INSERT ON settings WHEN NEW.key LIKE 'notion.%' BEGIN UPDATE board_gen SET n = n + 1; END;
CREATE TRIGGER IF NOT EXISTS board_gen_settings_u AFTER UPDATE ON settings WHEN NEW.key LIKE 'notion.%' BEGIN UPDATE board_gen SET n = n + 1; END;
CREATE TRIGGER IF NOT EXISTS board_gen_settings_d AFTER DELETE ON settings WHEN OLD.key LIKE 'notion.%' BEGIN UPDATE board_gen SET n = n + 1; END;

-- Claude transcripts are append-only JSONL files: remember how far each was read and on which
-- days someone typed, so a scan reads only what was added since.
CREATE TABLE IF NOT EXISTS claude_prompt_days (
  file TEXT PRIMARY KEY,
  read_to INTEGER NOT NULL,
  days TEXT NOT NULL
);
