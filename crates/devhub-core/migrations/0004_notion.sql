CREATE TABLE `notion_pages` (
	`id` text PRIMARY KEY NOT NULL,
	`data_source_id` text NOT NULL,
	`last_edited` text NOT NULL,
	`data` text NOT NULL
);
--> statement-breakpoint
CREATE TABLE `notion_sources` (
	`id` text PRIMARY KEY NOT NULL,
	`schema` text NOT NULL,
	`synced_at` text
);
--> statement-breakpoint
CREATE TABLE `task_links` (
	`page_id` text PRIMARY KEY NOT NULL,
	`branch` text,
	`claude_project_id` integer,
	`session_id` text,
	`updated_at` text NOT NULL
);
