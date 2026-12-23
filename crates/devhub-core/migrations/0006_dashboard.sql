CREATE TABLE `activity` (
	`id` integer PRIMARY KEY AUTOINCREMENT NOT NULL,
	`date` text NOT NULL,
	`page_id` text NOT NULL,
	`kind` text NOT NULL,
	`ref` text NOT NULL
);
--> statement-breakpoint
CREATE UNIQUE INDEX `activity_uniq` ON `activity` (`kind`,`page_id`,`date`,`ref`);--> statement-breakpoint
CREATE INDEX `activity_date` ON `activity` (`date`);--> statement-breakpoint
CREATE TABLE `task_status` (
	`page_id` text PRIMARY KEY NOT NULL,
	`option_id` text,
	`since` text NOT NULL
);
--> statement-breakpoint
CREATE TABLE `ts_overrides` (
	`date` text PRIMARY KEY NOT NULL,
	`records` text NOT NULL,
	`updated_at` text NOT NULL
);
