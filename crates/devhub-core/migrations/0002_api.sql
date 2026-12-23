CREATE TABLE `api_collections` (
	`id` integer PRIMARY KEY AUTOINCREMENT NOT NULL,
	`path` text NOT NULL,
	`name` text NOT NULL,
	`added_at` text NOT NULL
);
--> statement-breakpoint
CREATE UNIQUE INDEX `api_collections_path_unique` ON `api_collections` (`path`);--> statement-breakpoint
CREATE TABLE `http_history` (
	`id` integer PRIMARY KEY AUTOINCREMENT NOT NULL,
	`at` text NOT NULL,
	`method` text NOT NULL,
	`url` text NOT NULL,
	`request` text NOT NULL,
	`status` integer,
	`error` text,
	`time_ms` integer,
	`size` integer,
	`collection_id` integer,
	`request_id` text
);
