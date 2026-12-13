// Generated from openapi.json by scripts/gen-api. Do not edit: change the API and run the script.

export interface paths {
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
         * @description A waiting command is cancelled at once; a running one is asked to stop and reports
         *     `cancelled` when it does.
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
         *     `resync`: it missed events and should fetch what it shows again.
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
        /** Every root folder with its free space. */
        get: operations["listRootFolders"];
        put?: never;
        /**
         * Makes an existing directory the home of a media type's library.
         * @description The directory must exist, be readable and, outside safe mode, writable. Nothing in it is
         *     changed.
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
        /** Deletes a tag and detaches it from everything that carried it. */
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
         * @description No folder is created: that happens when something is imported.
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
         * @description They start in each version's own monitored state.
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
         * @description Every item starts in the version's monitored state.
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
         * Changes a version's name, profile or monitored state.
         * @description What is left out stays as it is.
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
        /** Sets whether items are monitored in one version. */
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
        /**
         * @description How a media type presents itself. Everything the interface needs to give the type its own
         *     area comes from here.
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
            /** @description Name of an icon in the interface's icon set. */
            icon: string;
            /**
             * @description The levels of items below a title, outermost first. Empty when the title itself is the
             *     only thing tracked, as with movies.
             */
            itemKinds: components["schemas"]["ItemKind"][];
            /** @description Name given to a title's first version. */
            defaultVersionName: string;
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
            /** Format: int32 */
            number?: number | null;
            name: string;
            foreignId?: string | null;
            data?: unknown;
            children?: components["schemas"]["NewItem"][];
        };
        NewRootFolder: {
            mediaType: string;
            path: string;
            name?: string | null;
        };
        NewTitle: {
            mediaType: string;
            foreignId: string;
            name: string;
            sortName?: string | null;
            /** Format: int32 */
            year?: number | null;
            overview?: string | null;
            data?: unknown;
            items?: components["schemas"]["NewItem"][];
            versions: components["schemas"]["NewVersion"][];
            tags?: number[];
        };
        NewVersion: {
            name: string;
            /** Format: int64 */
            rootFolderId: number;
            /** @description Folder name inside the root folder. Derived from the title when left out. */
            folder?: string | null;
            /** Format: int64 */
            profileId?: number | null;
            monitored?: boolean;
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
        Pong: {
            /** @description Always `OK`. */
            status: string;
        };
        /** @enum {string} */
        Priority: "high" | "normal" | "low";
        RootFolder: {
            /** Format: int64 */
            id: number;
            mediaType: string;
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
        /** @enum {string} */
        Status: "queued" | "started" | "completed" | "failed" | "cancelled" | "orphaned";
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
            /** @description Letters, digits and dashes, at most 100 characters; stored in lower case. */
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
            /** Format: int64 */
            minIntervalSecs: number;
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
             * @description Seconds between runs, no fewer than the task's `minIntervalSecs`; 0 turns scheduling
             *     off for the task.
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
            /** Format: int64 */
            rootFolderId: number | null;
            path: string;
            monitored: boolean;
            /** Format: date-time */
            addedAt: string;
        };
        VersionChange: {
            name?: string | null;
            /**
             * Format: int64
             * @description Left out: the profile stays as it is. Null clears it. (`Some(None)` clears the profile.)
             */
            profileId?: number | null;
            monitored?: boolean | null;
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
                /** @description Page to return, counted from 1. */
                page?: number;
                /** @description Titles per page, at most 1000. */
                pageSize?: number;
                sortBy?: "name" | "added" | "year";
                descending?: boolean;
                /** @description Case-insensitive text the name must contain. */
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
                /** @description Page to return, counted from 1. */
                page?: number;
                /** @description Records per page, at most 1000. */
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
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The root folders, without their unmapped folders */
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
