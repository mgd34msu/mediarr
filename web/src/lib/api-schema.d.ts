// Generated from openapi.json by scripts/gen-api. Do not edit: change the API and run the script.

export interface paths {
    "/backup": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Backups of every kind, newest first. */
        get: operations["listBackups"];
        put?: never;
        /**
         * Takes a backup archive and keeps it as a manual backup.
         * @description The archive is the request's body, as it is: not JSON and not a form. It is kept once it
         *     has been checked to be a backup; nothing is restored by this.
         *
         *     An upload that says how long it is (`Content-Length`) is refused with `409` before any of
         *     it is read when the filesystem of the backup folder has not that much room and 64 MiB to
         *     spare. Whatever it says, an upload is given up with `409` when the room runs out while it
         *     is written; nothing of it is kept then. No upload may be longer than 64 GiB (`400`).
         */
        post: operations["uploadBackup"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/backup/restore": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The restore waiting for the next start, or null when none is. */
        get: operations["getPendingRestore"];
        put?: never;
        post?: never;
        /**
         * Gives up the restore waiting for the next start.
         * @description Answered with `409` after a restore that requires a restart (PostgreSQL), until the
         *     restart: that restore cannot be given up.
         */
        delete: operations["cancelPendingRestore"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/backup/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * One backup with what its archive says it holds.
         * @description The archive is opened to answer this: one that is damaged is reported as such.
         */
        get: operations["getBackup"];
        put?: never;
        post?: never;
        /**
         * Deletes a backup's archive from the backup folder.
         * @description Answered with `409` while a backup is being made or restored, and after a restore that
         *     requires a restart, until the restart.
         */
        delete: operations["deleteBackup"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/backup/{id}/download": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The archive itself, as a file to save.
         * @description An archive holds the database, a manifest, and a copy of the configuration file the
         *     application was started with. That copy holds no secret: the values of settings named
         *     like a secret and the passwords inside addresses (the PostgreSQL password among them) are
         *     replaced by `(removed)`, and comments are left out. The manifest says under `config` what
         *     the archive holds of the file. Archives made by versions that did not say (`unstated`)
         *     hold the file as it was.
         */
        get: operations["downloadBackup"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/backup/{id}/restore": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Replaces the application's data with the backup's.
         * @description The application has to be restarted afterwards. With SQLite the data is only replaced at
         *     that restart, and until then the restore can be given up; the application goes on as
         *     before until it is restarted. With PostgreSQL the data has been replaced when this
         *     answers, and from that moment until the restart the application changes nothing: its
         *     command queue and scheduler are stopped, every request that would change something is
         *     answered with `409`, and `GET /system/status` says so under `restartRequired`.
         *
         *     Commands that were waiting or running when the backup was made are not carried on: after
         *     the restore they are `orphaned`, with a message that says they came from the backup.
         */
        post: operations["restoreBackup"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/command": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The commands that are waiting or running, then the most recently finished ones. */
        get: operations["listCommands"];
        put?: never;
        /**
         * Queues a command.
         * @description If the same command with the same body is already waiting or running, that one is
         *     returned instead of queueing the work twice.
         *
         *     Answered with `409` while a backup is being restored, and after a restore that requires a
         *     restart, until the restart.
         */
        post: operations["pushCommand"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/command/names": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Names of the commands that can be queued. */
        get: operations["listCommandNames"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/command/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One command, waiting, running or finished. */
        get: operations["getCommand"];
        put?: never;
        post?: never;
        /**
         * Cancels a command.
         * @description A waiting command is cancelled at once and is returned as `cancelled`. A running one is
         *     asked to stop and is returned as it is, still `started`: what becomes of it is seen when it
         *     ends. It ends as `cancelled` if it stopped because it was asked to, and as `completed` (or
         *     `failed`) if it finished its work without looking at the request. A command that has
         *     already ended is answered with `409`.
         *
         *     The statuses a command ends with say what happened: `completed`, `failed`, `cancelled`
         *     (stopped because a person asked), `stopped` (stopped because the application was shutting
         *     down; a scheduled task stopped this way runs again after the next start) and `orphaned`
         *     (the application went away while it ran, or it was unfinished in a backup that was
         *     restored).
         */
        delete: operations["cancelCommand"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/diskspace": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Free space of every filesystem in use: the data directory and each root folder. */
        get: operations["listDiskSpace"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/events": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Opens the realtime channel: a WebSocket that carries every change to a resource.
         * @description The server only sends. Each message is a JSON text frame of the shape `EventFrame`
         *     (`#/components/schemas/EventFrame`): first `hello`, then an `event` for each change, with
         *     the resource as the API returns it. A client that falls too far behind is told to
         *     `resync`: it missed events and should fetch what it shows again. A `ping` comes at least
         *     every 25 seconds, whatever else is sent.
         *
         *     A request that is not a WebSocket upgrade is turned away in plain text, not in the usual
         *     error shape.
         */
        get: operations["connectEvents"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/health": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The issues found by the most recent run of each health check. */
        get: operations["listHealthIssues"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/library/counts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** How many titles each media type has. */
        get: operations["countTitles"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/library/{mediaType}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One page of a media type's titles. */
        get: operations["listTitles"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/log": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One page of the records in the database, newest first. */
        get: operations["listLogRecords"];
        put?: never;
        post?: never;
        /**
         * Deletes every record from the database.
         * @description The log files are kept.
         */
        delete: operations["clearLogRecords"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/log/file": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The log files, newest first. */
        get: operations["listLogFiles"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/log/file/{name}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * One log file, as text.
         * @description Only a name from the list of log files is accepted.
         */
        get: operations["getLogFile"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/mediatype": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The media types this server knows, each with what the interface needs to give it an area. */
        get: operations["listMediaTypes"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/openapi.json": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** This description of the API, as an OpenAPI 3.1 document. */
        get: operations["getOpenApi"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/ping": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Answers when the server is up. */
        get: operations["ping"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/rootfolder": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every root folder with its free space, by media type and then by path. */
        get: operations["listRootFolders"];
        put?: never;
        /**
         * Makes an existing directory the home of a media type's library.
         * @description The directory must exist, be readable and, outside safe mode, writable. Nothing in it is
         *     changed. Links in the path are followed, and the path that is kept and returned is where
         *     they lead: two paths to one directory are one root folder.
         *
         *     A directory is refused (`400`) when it is, contains or lies inside the application's data
         *     directory, the folder the application runs from, or a directory of the operating system,
         *     and (`409`) when it is, contains or lies inside another root folder, of any media type.
         *     This holds in safe mode too. The name is at most 190 characters, the path at most 1000.
         */
        post: operations["addRootFolder"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/rootfolder/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One root folder with the folders in it that no tracked version uses. */
        get: operations["getRootFolder"];
        put?: never;
        post?: never;
        /**
         * Removes a root folder from the configuration.
         * @description Nothing on disk is touched, and versions that lived under it keep their paths.
         *
         *     Answered with `409` while a backup is being restored, and after a restore that requires a
         *     restart, until the restart.
         */
        delete: operations["deleteRootFolder"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/settings": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Names of the sections of settings. */
        get: operations["listSettingsSections"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/settings/{section}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One section of settings: what is saved, with defaults for anything missing. */
        get: operations["getSettings"];
        /**
         * Saves one section of settings.
         * @description Fields that are left out get their defaults; a field of the wrong type or a value the
         *     section refuses is an error and nothing is saved.
         *
         *     Answered with `409` while a backup is being restored, and after a restore that requires a
         *     restart, until the restart.
         */
        put: operations["putSettings"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/system/status": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** What is running: version, platform, database, safe mode and the media types. */
        get: operations["getSystemStatus"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/tag": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every tag, by label. */
        get: operations["listTags"];
        put?: never;
        /** Creates a tag. */
        post: operations["createTag"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/tag/detail": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every tag with the resources it is attached to. */
        get: operations["listTagDetails"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/tag/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One tag with the resources it is attached to. */
        get: operations["getTag"];
        /** Gives a tag another label. */
        put: operations["renameTag"];
        post?: never;
        /**
         * Deletes a tag that nothing carries.
         * @description A tag that is in use is not deleted: the answer is `409`, and its message names the kinds
         *     of resource that carry the tag, how many of each, and their ids. `GET /tag/detail` lists
         *     the same. Take the tag off those first, then delete it.
         */
        delete: operations["deleteTag"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/task": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The scheduled tasks, with when each last ran and when it runs next. */
        get: operations["listTasks"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/task/{name}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One scheduled task. */
        get: operations["getTask"];
        /** Changes how often a task runs. */
        put: operations["setTask"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/task/{name}/run": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Queues a task's command now, whatever its schedule says. */
        post: operations["runTask"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/title": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Adds a title with its items and at least one version to track.
         * @description No folder is created: that happens when something is imported. A title whose foreign id
         *     the media type already has (in any case) is a conflict, and so are two items with the
         *     same number beside each other, two items with the same foreign id, and two versions with
         *     the same name.
         */
        post: operations["addTitle"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/title/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One title with its versions and items. */
        get: operations["getTitle"];
        put?: never;
        post?: never;
        /**
         * Stops tracking a title.
         * @description Its files are not touched.
         */
        delete: operations["deleteTitle"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/title/{id}/items": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Adds items to a title, below one of its items or directly below the title.
         * @description They start in each version's own monitored state. An item whose number another item of
         *     its kind already has below the same parent, or whose foreign id another item of the title
         *     has, is a conflict, and then none of the items is added.
         */
        post: operations["addItems"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/title/{id}/tags": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Makes a title carry exactly the given tags. */
        put: operations["setTitleTags"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/title/{id}/version": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Adds another tracked version to a title.
         * @description Every item starts in the version's monitored state, except items of an exclusive kind: of
         *     those the version starts with the same ones monitored as the title's first version.
         */
        post: operations["addVersion"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/version/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /**
         * Changes a version.
         * @description Its name, where it lives, whether it is monitored, its settings and its tags can change;
         *     what is left out stays as it is. Nothing on disk is moved: giving a root folder or a
         *     folder tells the application where the version's folder is. The folder must lie inside a
         *     root folder of the title's media type.
         */
        put: operations["updateVersion"];
        post?: never;
        /**
         * Stops tracking a version.
         * @description Its files are not touched. A title's only version cannot be removed; delete the title
         *     instead.
         */
        delete: operations["deleteVersion"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/version/{id}/monitored": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /**
         * Sets whether items are monitored in one version.
         * @description Some kinds of item are exclusive (see the media type): of those below one parent, exactly
         *     one is the monitored one. Monitoring one of them takes the place of the one that was;
         *     asking for one of them not to be monitored is a conflict; and they keep their state when
         *     a change is carried down to descendants.
         */
        put: operations["setItemsMonitored"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
}
export type webhooks = Record<string, never>;
export interface components {
    schemas: {
        /** @enum {string} */
        Action: "created" | "updated" | "deleted" | "sync";
        /**
         * Format: binary
         * @description A backup archive: the bytes of a zip file, as they are.
         */
        Archive: string;
        /** @description A backup, and what its archive says it holds. */
        BackupDetail: {
            /** Format: int64 */
            id: number;
            /** @description File name of the archive. */
            name: string;
            kind: components["schemas"]["BackupKind"];
            /**
             * Format: int64
             * @description Size of the archive in bytes.
             */
            size: number;
            /**
             * Format: date-time
             * @description When the backup was made.
             */
            time: string;
            /** @description What the archive says about itself. */
            manifest: components["schemas"]["Manifest"];
        };
        /** @description One backup archive in the backup folder. */
        BackupInfo: {
            /**
             * Format: int64
             * @description Derived from kind and file name: the same archive has the same id after a restart and
             *     after the database was restored.
             */
            id: number;
            /** @description File name of the archive. */
            name: string;
            kind: components["schemas"]["BackupKind"];
            /**
             * Format: int64
             * @description Size of the archive in bytes.
             */
            size: number;
            /**
             * Format: date-time
             * @description When the backup was made: the time in its name, or the file's modification time when
             *     the name carries none.
             */
            time: string;
        };
        /**
         * @description Why a backup was made, which decides its folder and whether it is removed with age.
         * @enum {string}
         */
        BackupKind: "manual" | "scheduled" | "update";
        /** @description Where backups go and how long they are kept. */
        BackupSettings: {
            /**
             * @description The backup folder. A relative path is inside the data directory; an absolute path may
             *     be anywhere the application can write (in safe mode: nowhere outside the data directory).
             * @default backups
             */
            folder: string;
            /**
             * Format: int32
             * @description Days between scheduled backups; 0 turns scheduled backups off.
             * @default 7
             */
            intervalDays: number;
            /**
             * Format: int32
             * @description Days after which scheduled and update backups are removed.
             * @default 28
             */
            retentionDays: number;
        };
        Cancelled: {
            /** @description Whether a restore was waiting. */
            cancelled: boolean;
        };
        /** @description One choice of a setting that takes one of a fixed set of values. */
        Choice: {
            /** @description What is stored. */
            value: string;
            /** @description What is shown. */
            label: string;
        };
        Cleared: {
            /**
             * Format: int64
             * @description How many records were deleted.
             */
            removed: number;
        };
        Command: {
            /** Format: int64 */
            id: number;
            name: string;
            label: string;
            body: unknown;
            priority: components["schemas"]["Priority"];
            status: components["schemas"]["Status"];
            trigger: components["schemas"]["Trigger"];
            /** Format: date-time */
            queuedAt: string;
            /** Format: date-time */
            startedAt: string | null;
            /** Format: date-time */
            endedAt: string | null;
            /**
             * Format: int64
             * @description Milliseconds between start and end, once ended.
             */
            durationMs: number | null;
            message: string | null;
        };
        /**
         * @description What an archive holds of the configuration file.
         * @enum {string}
         */
        ConfigCopy: "unstated" | "absent" | "secretsRemoved" | "leftOut";
        /** @description One field of the data a title or an item carries, as the interface should show it. */
        DataField: {
            /** @description Name of the property inside `data`. */
            key: string;
            label: string;
            /**
             * @description What kind of value a field of `title.data` or `item.data` holds.
             * @enum {string}
             */
            kind: "text" | "integer" | "boolean" | "date";
            /** @description Whether the field is a column where titles, or the items of a title, are listed. */
            inList: boolean;
            /**
             * @description Whether the field is shown on the page of the title, or with the item when it is
             *     looked at on its own.
             */
            inDetail: boolean;
            /**
             * @description Whether lists can be ordered by this field. For a field of a title this makes
             *     `data.<key>` one of the list's sort keys.
             */
            sortable: boolean;
        };
        /** @description Free space of one filesystem in use by the application. */
        DiskSpace: {
            path: string;
            label: string;
            /** Format: int64 */
            freeSpace: number;
            /** Format: int64 */
            totalSpace: number;
        };
        /** @description Error body returned by every API endpoint. */
        ErrorBody: {
            /**
             * @description Stable identifier of the kind of error: `not_found`, `invalid`, `conflict`,
             *     `safe_mode`, `refused` or `internal`.
             */
            code: string;
            message: string;
        };
        Event: {
            /**
             * Format: int64
             * @description Position of the event in this process's stream; strictly increasing.
             */
            seq: number;
            /** Format: date-time */
            at: string;
            /** @description What kind of thing changed, for example `tag`, `command` or `health`. */
            resource: string;
            action: components["schemas"]["Action"];
            /**
             * Format: int64
             * @description The changed resource's id, when it has one.
             */
            id: number | null;
            /** @description The resource after the change, as the API returns it; null when deleted. */
            body: unknown;
        };
        /** @description One message on the realtime channel; `type` says which kind. */
        EventFrame: {
            /** @description Version of the server. */
            version: string;
            safeMode: boolean;
            /** @enum {string} */
            type: "hello";
        } | (components["schemas"]["Event"] & {
            /** @enum {string} */
            type: "event";
        }) | {
            /** Format: int64 */
            skipped: number;
            /** @enum {string} */
            type: "resync";
        } | {
            /** @enum {string} */
            type: "ping";
        };
        HealthIssue: {
            /** @description Name of the check that reported it. */
            source: string;
            level: components["schemas"]["Level"];
            message: string;
        };
        /** @description How long finished things are kept. */
        HistorySettings: {
            /**
             * Format: int32
             * @description Days a finished command stays in the command history.
             * @default 7
             */
            commandHistoryDays: number;
        };
        Item: {
            /** Format: int64 */
            id: number;
            /** Format: int64 */
            titleId: number;
            /** Format: int64 */
            parentId: number | null;
            kind: string;
            /** Format: int32 */
            number: number | null;
            name: string;
            foreignId: string | null;
            data: unknown;
            /** @description Ids of the versions in which this item is monitored. */
            monitoredIn: number[];
        };
        /** @description One level of the items below a title, for example `season` or `episode`. */
        ItemKind: {
            id: string;
            label: string;
            plural: string;
            /** @description Whether items of this kind are ordered by number (seasons, episodes, tracks). */
            numbered: boolean;
            /**
             * @description Whether exactly one item of this kind below the same parent is the monitored one, in
             *     each version: the release of an album that is wanted, out of the releases there are.
             *     Monitoring another one takes the place of the one before; the last cannot be given up.
             */
            exclusive: boolean;
            /** @description The fields of the data an item of this kind carries (`item.data`). */
            fields: components["schemas"]["DataField"][];
        };
        ItemsInput: {
            /**
             * Format: int64
             * @description The item the new ones go below; left out or null, they go directly below the title.
             */
            parentId?: number | null;
            items: components["schemas"]["NewItem"][];
        };
        /** @enum {string} */
        Level: "notice" | "warning" | "error";
        /** @description A log file in the log directory. */
        LogFile: {
            name: string;
            /**
             * Format: int64
             * @description Size in bytes.
             */
            size: number;
            /** Format: date-time */
            modified: string;
        };
        /** @enum {string} */
        LogLevel: "trace" | "debug" | "info" | "warn" | "error";
        /** @description A log record as stored in the database. */
        LogRecord: {
            /** Format: int64 */
            id: number;
            /** Format: date-time */
            time: string;
            level: components["schemas"]["LogLevel"];
            /** @description Where the record came from: the `tracing` target, normally a module path. */
            logger: string;
            message: string;
            /** @description The event's named values other than the message. */
            fields: {
                [key: string]: unknown;
            };
        };
        /** @description Log settings that can be changed while the application runs. */
        LogSettings: {
            /**
             * @description Lowest level written to the log file.
             * @default info
             */
            fileLevel: components["schemas"]["LogLevel"];
            /**
             * @description Lowest level stored in the database.
             * @default info
             */
            databaseLevel: components["schemas"]["LogLevel"];
            /**
             * Format: int64
             * @description Size in bytes at which the log file is set aside and a new one is started.
             * @default 1048576
             */
            rotateSizeBytes: number;
            /**
             * Format: int32
             * @description How many log files exist at most, counting the one being written.
             * @default 50
             */
            filesKept: number;
            /**
             * Format: int32
             * @description Age in days at which database records are deleted by the `TrimLogs` command.
             * @default 7
             */
            databaseRetentionDays: number;
        };
        /** @description What an archive says about itself, stored in it as `backup.json`. */
        Manifest: {
            /**
             * Format: int32
             * @description Version of the archive layout.
             */
            format: number;
            /** @description Version of the application that made the backup. */
            version: string;
            /** Format: date-time */
            createdAt: string;
            /** @description `sqlite` or `postgres`. */
            engine: string;
            /** @description The migrations applied to the database, in the order the application lists them. */
            migrations: string[];
            /** @description Number of rows of every table, the migration record table included. */
            tables: {
                [key: string]: number;
            };
            /**
             * @description What the archive holds of the configuration file. Read as `unstated` from archives
             *     made before it was written; always written.
             */
            config: components["schemas"]["ConfigCopy"];
        };
        /**
         * @description How a media type presents itself. Everything the interface needs to give the type its own
         *     area comes from here: nothing about a media type is written into the interface.
         */
        MediaTypeDescriptor: {
            /** @description Stable identifier stored with every title, for example `movie`. */
            id: string;
            /** @description Name of the area in the interface and in URLs, for example `movies`. */
            area: string;
            label: string;
            plural: string;
            /** @description What one title is called, for example `Series` or `Artist`. */
            titleLabel: string;
            titlePlural: string;
            /** @description Name of the icon, for interfaces that have a drawing of their own under that name. */
            icon: string;
            /**
             * @description The icon itself: SVG path data for a drawing 24 units wide and high, drawn as an
             *     outline (stroked, not filled). Path commands and numbers only.
             */
            iconPath: string;
            /**
             * @description The levels of items below a title, outermost first. Empty when the title itself is the
             *     only thing tracked, as with movies.
             */
            itemKinds: components["schemas"]["ItemKind"][];
            /** @description Name given to a title's first version. */
            defaultVersionName: string;
            /** @description The fields of the data a title carries (`title.data`). */
            titleFields: components["schemas"]["DataField"][];
            /** @description The settings each version of a title has (`version.data`). */
            versionFields: components["schemas"]["SettingField"][];
            /** @description The sections of settings the media type owns, as the settings API serves them. */
            settings: components["schemas"]["SettingsSection"][];
            /** @description What the list of titles can be ordered by; the first is the usual order. */
            sortKeys: components["schemas"]["SortKey"][];
        };
        MonitoredInput: {
            /** @description Items of the version's title. */
            itemIds: number[];
            monitored: boolean;
            /** @description Whether everything below each item follows. */
            withDescendants?: boolean;
        };
        NewCommand: {
            /** @description One of the names the command name list gives. */
            name: string;
            /** @description What the command should work on; each command says what it takes. Most take nothing. */
            body?: unknown;
            priority?: components["schemas"]["Priority"];
        };
        NewItem: {
            kind: string;
            /**
             * Format: int32
             * @description Unique among the items of the same kind below the same parent.
             */
            number?: number | null;
            /** @description At most 500 characters. An item needs a name or a number. */
            name: string;
            /** @description At most 190 characters; unique within the title, without regard to case. */
            foreignId?: string | null;
            data?: unknown;
            children?: components["schemas"]["NewItem"][];
        };
        NewRootFolder: {
            mediaType: string;
            /**
             * @description An absolute path to an existing directory, at most 1000 characters once links in it
             *     are followed.
             */
            path: string;
            /**
             * @description What to call the root folder, at most 190 characters; the directory's own name when
             *     left out.
             */
            name?: string | null;
        };
        NewTitle: {
            mediaType: string;
            /**
             * @description The id the title has at its metadata source, at most 190 characters. Compared without
             *     regard to case.
             */
            foreignId: string;
            /** @description At most 500 characters. */
            name: string;
            /** @description The name the title is sorted by. Derived from the name when left out. */
            sortName?: string | null;
            /** Format: int32 */
            year?: number | null;
            /** @description At most 20000 characters. */
            overview?: string | null;
            /**
             * @description What only this media type knows about the title. The fields the media type declares
             *     (`titleFields`) must be of their kinds.
             */
            data?: unknown;
            items?: components["schemas"]["NewItem"][];
            versions: components["schemas"]["NewVersion"][];
            tags?: number[];
        };
        NewVersion: {
            /** @description At most 100 characters; unique within the title, without regard to case. */
            name: string;
            /** Format: int64 */
            rootFolderId: number;
            /** @description Folder name inside the root folder. Derived from the title when left out. */
            folder?: string | null;
            /** @description Profiles do not exist yet: leave this out, or give null. */
            profileId?: null;
            monitored?: boolean;
            /**
             * @description The settings of this version that its media type declares (`versionFields`). Those
             *     left out get their defaults.
             */
            data?: unknown;
            /** @description Tags of this version alone, besides the tags of its title. */
            tags?: number[];
        };
        /** @description One page of a longer list. */
        Page_LogRecord: {
            /** Format: int64 */
            page: number;
            /** Format: int64 */
            pageSize: number;
            /** Format: int64 */
            total: number;
            records: components["schemas"]["LogRecord"][];
        };
        /** @description One page of a longer list. */
        Page_Title: {
            /** Format: int64 */
            page: number;
            /** Format: int64 */
            pageSize: number;
            /** Format: int64 */
            total: number;
            records: components["schemas"]["Title"][];
        };
        /** @description A SQLite restore that waits for the next start. */
        PendingRestore: {
            /** @description File name of the backup the waiting database came from. */
            backup: string;
            /** Format: date-time */
            requestedAt: string;
        };
        Pong: {
            /** @description Always `OK`. */
            status: string;
        };
        /** @enum {string} */
        Priority: "high" | "normal" | "low";
        /** @description Why the application has to be restarted before it changes anything again. */
        RestartRequired: {
            /** @description What happened, in a sentence for people. */
            reason: string;
            /** Format: date-time */
            since: string;
        };
        /** @description How a restore ended. */
        RestoreOutcome: {
            backup: components["schemas"]["BackupInfo"];
            engine: string;
            /** @description Always true: after a restore the running application no longer matches its data. */
            restartRequired: boolean;
            /**
             * @description True when the data is only replaced at the next start (SQLite); false when it has
             *     been replaced already (PostgreSQL).
             */
            pending: boolean;
            message: string;
        };
        RootFolder: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            /** @description The directory, with every link in the path that was given followed. */
            path: string;
            name: string;
            /** Format: date-time */
            createdAt: string;
            /** @description Whether the directory can be read right now. */
            accessible: boolean;
            /** Format: int64 */
            freeSpace: number | null;
            /** Format: int64 */
            totalSpace: number | null;
            /** @description Folders inside the root folder that no tracked version uses. Filled only when asked for. */
            unmappedFolders: components["schemas"]["UnmappedFolder"][];
        };
        /** @description One setting, as the interface should offer it. */
        SettingField: {
            /** @description Name of the property in the settings document. */
            key: string;
            label: string;
            /** @description A sentence or two for whoever is about to change the setting. */
            help: string;
            /** @description What kind of value a setting takes, with its limits. */
            kind: {
                /** @enum {string} */
                type: "boolean";
            } | {
                /** Format: int64 */
                min: number;
                /** Format: int64 */
                max: number;
                /** @enum {string} */
                type: "integer";
            } | {
                /** Format: int32 */
                maxLength: number;
                /** @enum {string} */
                type: "text";
            } | {
                options: components["schemas"]["Choice"][];
                /** @enum {string} */
                type: "oneOf";
            };
            /** @description The value the setting has until it is changed. */
            default: unknown;
        };
        /**
         * @description One section of settings, as a document.
         *
         *     What is in it depends on the section: each section has a schema of its own among the
         *     components (`history` is a `HistorySettings`, `logs` a `LogSettings`), and media types
         *     bring sections of their own. A field left out when saving gets its default.
         */
        SettingsDocument: {
            [key: string]: unknown;
        };
        /** @description A section of settings a module owns, with the fields the interface offers for it. */
        SettingsSection: {
            /** @description Name of the section in the settings API. */
            key: string;
            label: string;
            fields: components["schemas"]["SettingField"][];
        };
        /** @description Something the list of a media type's titles can be ordered by. */
        SortKey: {
            /**
             * @description What is given as `sortBy`: `name`, `added`, `year`, or `data.<key>` for a sortable
             *     field of the title's data.
             */
            id: string;
            label: string;
        };
        /**
         * @description Where a command is in its life.
         *
         *     A command only ever moves forward: from `queued` to `started` to one of the final values,
         *     or from `queued` straight to `cancelled`. Nothing moves it back.
         * @enum {string}
         */
        Status: "queued" | "started" | "completed" | "failed" | "cancelled" | "stopped" | "orphaned";
        SystemStatus: {
            appName: string;
            version: string;
            safeMode: boolean;
            /**
             * @description Services that are read-only for this process whatever its settings say (the live
             *     environment file).
             */
            readOnlyServices: string[];
            /** Format: date-time */
            startedAt: string;
            os: string;
            arch: string;
            /** @description `sqlite` or `postgres`. */
            databaseEngine: string;
            databaseVersion: string;
            dataDir: string;
            /** @description Path the application is served under; empty when it is served at the root. */
            urlBase: string;
            mediaTypes: components["schemas"]["MediaTypeDescriptor"][];
            restartRequired: components["schemas"]["RestartRequired"] | null;
        };
        Tag: {
            /** Format: int64 */
            id: number;
            label: string;
        };
        /** @description A tag with the resources it is attached to, grouped by kind. */
        TagDetail: {
            /** Format: int64 */
            id: number;
            label: string;
            /** @description Resource kind to the ids of resources carrying the tag. */
            usage: {
                [key: string]: number[];
            };
            usageCount: number;
        };
        TagInput: {
            /**
             * @description Letters, digits and dashes, at most 100 characters; stored in lower case and in
             *     Unicode's composed form, so a letter typed as a letter and a separate accent is the
             *     same label as the accented letter.
             */
            label: string;
        };
        TagsInput: {
            /** @description Ids of the tags the title carries from now on; every one must exist. */
            tags: number[];
        };
        Task: {
            name: string;
            label: string;
            /**
             * Format: int64
             * @description Seconds between runs; 0 when the task only runs by hand.
             */
            intervalSecs: number;
            /**
             * Format: int64
             * @description The fewest seconds between runs the task can be set to.
             */
            minIntervalSecs: number;
            /**
             * Format: int64
             * @description The most seconds between runs the task can be set to.
             */
            maxIntervalSecs: number;
            /** Format: date-time */
            lastExecution: string | null;
            /** Format: date-time */
            lastStart: string | null;
            /** Format: int64 */
            lastDurationMs: number | null;
            /** Format: date-time */
            nextExecution: string | null;
        };
        TaskChange: {
            /**
             * Format: int64
             * @description Seconds between runs, no fewer than the task's `minIntervalSecs` and no more than its
             *     `maxIntervalSecs`; 0 turns scheduling off for the task. Anything else is answered
             *     with `400`.
             */
            intervalSecs: number;
        };
        Title: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            foreignId: string;
            name: string;
            sortName: string;
            /** Format: int32 */
            year: number | null;
            overview: string | null;
            data: unknown;
            /** Format: date-time */
            addedAt: string;
            /** Format: date-time */
            updatedAt: string;
            tags: number[];
            versions: components["schemas"]["Version"][];
        };
        TitleDetail: components["schemas"]["Title"] & {
            items: components["schemas"]["Item"][];
        };
        /** @enum {string} */
        Trigger: "manual" | "scheduled" | "system";
        UnmappedFolder: {
            name: string;
            path: string;
        };
        Version: {
            /** Format: int64 */
            id: number;
            /** Format: int64 */
            titleId: number;
            name: string;
            /** Format: int32 */
            position: number;
            /** Format: int64 */
            profileId: number | null;
            /**
             * Format: int64
             * @description Null when the root folder was removed; it comes back when a root folder that contains
             *     the path is added again.
             */
            rootFolderId: number | null;
            path: string;
            monitored: boolean;
            /** @description The settings of this version, every one its media type declares. */
            data: unknown;
            /** @description Tags of this version alone. */
            tags: number[];
            /** Format: date-time */
            addedAt: string;
        };
        VersionChange: {
            name?: string | null;
            /**
             * Format: int64
             * @description The root folder the version lives under from now on. Without `folder`, the version
             *     keeps its folder name and moves to this root folder.
             */
            rootFolderId?: number | null;
            /**
             * @description The folder of the version: a name inside the root folder, or a whole path, which must
             *     lie inside the root folder (the one given, else the one of this media type that
             *     contains the path).
             */
            folder?: string | null;
            /** @description Profiles do not exist yet: leave this out, or give null. */
            profileId?: null;
            monitored?: boolean | null;
            /**
             * @description Settings to change. Those given replace the stored ones of the same name; the others
             *     stay as they are.
             */
            data?: unknown;
            /** @description The tags the version carries from now on. */
            tags?: number[] | null;
        };
    };
    responses: never;
    parameters: never;
    requestBodies: never;
    headers: never;
    pathItems: never;
}
export type $defs = Record<string, never>;
export interface operations {
    listBackups: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The backups */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BackupInfo"][];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    uploadBackup: {
        parameters: {
            query?: {
                /** @description The file's name on the sender's side. Kept when it is a plain `.zip` name. */
                name?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** @description The archive */
        requestBody: {
            content: {
                "application/zip": components["schemas"]["Archive"];
            };
        };
        responses: {
            /** @description The backup that was kept */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BackupInfo"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getPendingRestore: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The waiting restore, or null */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["PendingRestore"] | null;
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    cancelPendingRestore: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Whether there was one to give up */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Cancelled"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getBackup: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the backup */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The backup */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BackupDetail"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    deleteBackup: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the backup */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The backup was deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    downloadBackup: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the backup */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The archive, a zip file */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/zip": components["schemas"]["Archive"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    restoreBackup: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the backup */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description What was done, and what is left to do */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RestoreOutcome"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listCommands: {
        parameters: {
            query?: {
                /**
                 * @description How many finished commands to include after the waiting and running ones; 50 unless
                 *     given, and never more than 1000.
                 */
                finished?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The commands */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Command"][];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    pushCommand: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NewCommand"];
            };
        };
        responses: {
            /** @description The queued command, or the one already doing this work */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Command"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `invalid`: the body is JSON but not of the described shape: a field is missing, has the
             *     wrong type, or is not one the operation knows. (One wrong type is answered with `400`
             *     instead: anything but text where one of a fixed set of words is expected.)
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listCommandNames: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The command names */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": string[];
                };
            };
        };
    };
    getCommand: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the command */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The command */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Command"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    cancelCommand: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the command */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The command as it is now */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Command"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listDiskSpace: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description One entry per filesystem */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiskSpace"][];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    connectEvents: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The connection is now a WebSocket carrying `EventFrame` messages */
            101: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Not a WebSocket upgrade request; the body says what is missing */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "text/plain": string;
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description The connection cannot be upgraded */
            426: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "text/plain": string;
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listHealthIssues: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description What needs attention, most severe first; empty when all is well */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["HealthIssue"][];
                };
            };
        };
    };
    countTitles: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Media type id to number of titles */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        [key: string]: number;
                    };
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listTitles: {
        parameters: {
            query?: {
                /** @description Page to return, counted from 1; 0 counts as 1. There is no page above the maximum. */
                page?: number;
                /** @description Titles per page. 0 counts as 1, and anything above 1000 as 1000. */
                pageSize?: number;
                /**
                 * @description One of the media type's sort keys (`sortKeys` of the media type): `name`, `added`,
                 *     `year`, or `data.<key>` for a sortable field of the title's data. Titles without a
                 *     value for the key come first, and last when descending.
                 */
                sortBy?: string;
                descending?: boolean;
                /** @description Text the name must contain. Case, accents and punctuation make no difference. */
                search?: string;
            };
            header?: never;
            path: {
                /** @description Id of the media type, for example `movie` */
                mediaType: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description One page of titles */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_Title"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listLogRecords: {
        parameters: {
            query?: {
                /** @description Page to return, counted from 1; 0 counts as 1. There is no page above the maximum. */
                page?: number;
                /** @description Records per page. 0 counts as 1, and anything above 1000 as 1000. */
                pageSize?: number;
                /** @description Only records at this level or above. */
                minLevel?: "trace" | "debug" | "info" | "warn" | "error";
                /** @description Text the message or the logger must contain, in any case. */
                search?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description One page of records */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_LogRecord"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    clearLogRecords: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description How much was deleted */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Cleared"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listLogFiles: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The log files */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LogFile"][];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getLogFile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Name of the file, exactly as the list of log files gives it */
                name: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The file's contents */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "text/plain": string;
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listMediaTypes: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The media types, in a fixed order */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaTypeDescriptor"][];
                };
            };
        };
    };
    getOpenApi: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The OpenAPI document */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        [key: string]: unknown;
                    };
                };
            };
        };
    };
    ping: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The server is up */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Pong"];
                };
            };
        };
    };
    listRootFolders: {
        parameters: {
            query?: {
                /** @description Only the root folders of this media type, by its id (for example `movie`). */
                mediaType?: string;
                /**
                 * @description `true` to list, for every root folder, the folders in it that no tracked version
                 *     uses. One request then answers for all root folders, and the versions are read once
                 *     for all of them.
                 */
                unmapped?: boolean;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The root folders; their unmapped folders are listed only when asked for */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RootFolder"][];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    addRootFolder: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NewRootFolder"];
            };
        };
        responses: {
            /** @description The new root folder */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RootFolder"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `invalid`: the body is JSON but not of the described shape: a field is missing, has the
             *     wrong type, or is not one the operation knows. (One wrong type is answered with `400`
             *     instead: anything but text where one of a fixed set of words is expected.)
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getRootFolder: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the root folder */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The root folder */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RootFolder"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    deleteRootFolder: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the root folder */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The root folder is no longer configured */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listSettingsSections: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The section names, sorted */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": string[];
                };
            };
        };
    };
    getSettings: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Name of the section, for example `history` */
                section: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The section */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SettingsDocument"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    putSettings: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Name of the section, for example `history` */
                section: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SettingsDocument"];
            };
        };
        responses: {
            /** @description The section as saved, complete */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SettingsDocument"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getSystemStatus: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The running application */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SystemStatus"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listTags: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The tags */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Tag"][];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    createTag: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["TagInput"];
            };
        };
        responses: {
            /** @description The new tag */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Tag"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `invalid`: the body is JSON but not of the described shape: a field is missing, has the
             *     wrong type, or is not one the operation knows. (One wrong type is answered with `400`
             *     instead: anything but text where one of a fixed set of words is expected.)
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listTagDetails: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The tags and their use */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TagDetail"][];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getTag: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the tag */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The tag and its use */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TagDetail"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    renameTag: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the tag */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["TagInput"];
            };
        };
        responses: {
            /** @description The tag with its new label */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Tag"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `invalid`: the body is JSON but not of the described shape: a field is missing, has the
             *     wrong type, or is not one the operation knows. (One wrong type is answered with `400`
             *     instead: anything but text where one of a fixed set of words is expected.)
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    deleteTag: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the tag */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The tag is gone */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listTasks: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The tasks */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Task"][];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getTask: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Name of the task, which is the name of its command */
                name: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The task */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Task"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    setTask: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Name of the task, which is the name of its command */
                name: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["TaskChange"];
            };
        };
        responses: {
            /** @description The task with its new interval */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Task"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `invalid`: the body is JSON but not of the described shape: a field is missing, has the
             *     wrong type, or is not one the operation knows. (One wrong type is answered with `400`
             *     instead: anything but text where one of a fixed set of words is expected.)
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    runTask: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Name of the task, which is the name of its command */
                name: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The queued command, or the one already doing this work */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Command"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    addTitle: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NewTitle"];
            };
        };
        responses: {
            /** @description The new title */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TitleDetail"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `invalid`: the body is JSON but not of the described shape: a field is missing, has the
             *     wrong type, or is not one the operation knows. (One wrong type is answered with `400`
             *     instead: anything but text where one of a fixed set of words is expected.)
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getTitle: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the title */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The title */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TitleDetail"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    deleteTitle: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the title */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The title is no longer tracked */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    addItems: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the title */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ItemsInput"];
            };
        };
        responses: {
            /** @description The title with its new items */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TitleDetail"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `invalid`: the body is JSON but not of the described shape: a field is missing, has the
             *     wrong type, or is not one the operation knows. (One wrong type is answered with `400`
             *     instead: anything but text where one of a fixed set of words is expected.)
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    setTitleTags: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the title */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["TagsInput"];
            };
        };
        responses: {
            /** @description The title with its new tags */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TitleDetail"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `invalid`: the body is JSON but not of the described shape: a field is missing, has the
             *     wrong type, or is not one the operation knows. (One wrong type is answered with `400`
             *     instead: anything but text where one of a fixed set of words is expected.)
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    addVersion: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the title */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NewVersion"];
            };
        };
        responses: {
            /** @description The new version */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Version"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `invalid`: the body is JSON but not of the described shape: a field is missing, has the
             *     wrong type, or is not one the operation knows. (One wrong type is answered with `400`
             *     instead: anything but text where one of a fixed set of words is expected.)
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    updateVersion: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the version */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["VersionChange"];
            };
        };
        responses: {
            /** @description The version as it is now */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Version"];
                };
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `invalid`: the body is JSON but not of the described shape: a field is missing, has the
             *     wrong type, or is not one the operation knows. (One wrong type is answered with `400`
             *     instead: anything but text where one of a fixed set of words is expected.)
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    deleteVersion: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the version */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The version is no longer tracked */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    setItemsMonitored: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the version */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MonitoredInput"];
            };
        };
        responses: {
            /** @description The items are monitored as asked */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `invalid`: the request cannot be carried out as given: a value that is not accepted, a
             *     parameter that does not parse, a body that is not JSON. The message says what to change.
             */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `refused`: the request was made by a page of another site. */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `not_found`: what the address names does not exist. */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `conflict`: the request cannot be carried out in the current state, for example
             *     because the name is taken.
             */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body is larger than the server reads (2 MiB). */
            413: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `invalid`: the body was not sent as JSON (`Content-Type: application/json`). */
            415: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `invalid`: the body is JSON but not of the described shape: a field is missing, has the
             *     wrong type, or is not one the operation knows. (One wrong type is answered with `400`
             *     instead: anything but text where one of a fixed set of words is expected.)
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
}
