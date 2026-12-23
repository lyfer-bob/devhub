CREATE TABLE `connections` (
	`id` text PRIMARY KEY NOT NULL,
	`state` text DEFAULT 'off' NOT NULL,
	`account` text,
	`verified` integer DEFAULT false NOT NULL,
	`claude_mode` text,
	`updated_at` text NOT NULL
);
--> statement-breakpoint
CREATE TABLE `settings` (
	`key` text PRIMARY KEY NOT NULL,
	`value` text NOT NULL,
	`updated_at` text NOT NULL
);
