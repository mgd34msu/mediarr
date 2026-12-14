// Generated from openapi.json by scripts/gen-api. Do not edit: change the API and run the script.

export interface paths {
    "/appprofile": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every app profile: which kinds of search indexers with it take part in. */
        get: operations["listAppProfiles"];
        put?: never;
        post: operations["createAppProfile"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/appprofile/schema": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** A new app profile's defaults. */
        get: operations["appProfileSchema"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/appprofile/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["getAppProfile"];
        put: operations["updateAppProfile"];
        post?: never;
        /** Deletes an app profile no indexer uses; the last one stays. */
        delete: operations["deleteAppProfile"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/autotagging": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The rules, by name. */
        get: operations["listAutoTags"];
        put?: never;
        /** Saves a rule. */
        post: operations["createAutoTag"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/autotagging/apply": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Applies the rules to titles now, adding the tags of the rules they meet and removing those
         *     of rules with `removeTagsAutomatically` that they no longer meet.
         */
        post: operations["applyAutoTags"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/autotagging/schema": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The kinds of condition a rule can have, and what value each takes. */
        get: operations["getAutoTagSchema"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/autotagging/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One rule. */
        get: operations["getAutoTag"];
        /** Replaces a rule. */
        put: operations["updateAutoTag"];
        post?: never;
        /** Deletes a rule. Tags it gave stay where they are. */
        delete: operations["deleteAutoTag"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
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
    "/blocklist": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The blocked releases, newest first. */
        get: operations["listBlocklist"];
        put?: never;
        post?: never;
        /** Removes several entries from the blocklist; their releases may be grabbed again. */
        delete: operations["removeFromBlocklist"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/blocklist/clear": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Empties the blocklist. */
        post: operations["clearBlocklist"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/blocklist/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** Removes one entry from the blocklist. */
        delete: operations["deleteBlocklistEntry"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/calendar": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** What comes out between two days, for every media type with release dates. */
        get: operations["calendar"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/calendar/feed.ics": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The calendar as an iCalendar feed, for calendar applications. */
        get: operations["calendarFeed"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/collection": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every collection the movies of the library belong to. */
        get: operations["listCollections"];
        /** Changes several collections at once. */
        put: operations["editCollections"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/collection/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One collection. */
        get: operations["getCollection"];
        /** Changes a collection. Monitoring one adds its films that are not in the library yet. */
        put: operations["updateCollection"];
        post?: never;
        /** Forgets a collection. It comes back when a movie of it is refreshed. */
        delete: operations["deleteCollection"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/collection/{id}/refresh": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Reads a collection from TMDB again. */
        post: operations["refreshCollection"];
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
    "/customfilter": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The saved filters, by name. */
        get: operations["listCustomFilters"];
        put?: never;
        /** Saves a filter. */
        post: operations["createCustomFilter"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/customfilter/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One saved filter. */
        get: operations["getCustomFilter"];
        /** Replaces a saved filter. */
        put: operations["updateCustomFilter"];
        post?: never;
        /** Deletes a saved filter. */
        delete: operations["deleteCustomFilter"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/customformat": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The custom formats of a media type. */
        get: operations["listCustomFormats"];
        put?: never;
        /** Adds a custom format. */
        post: operations["createCustomFormat"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/customformat/bulk": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** Deletes several custom formats: all of them or none. */
        delete: operations["deleteCustomFormats"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/customformat/import": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Imports custom formats written as upstream or the TRaSH guides export them: one format or
         *     a list of them, `fields` as an object or as a list of `{name, value}`. All are added, or
         *     none.
         */
        post: operations["importCustomFormats"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/customformat/schema": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The conditions a custom format of the media type can have, with their fields. */
        get: operations["customFormatSchema"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/customformat/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One custom format. */
        get: operations["getCustomFormat"];
        /** Changes a custom format. */
        put: operations["updateCustomFormat"];
        post?: never;
        /** Deletes a custom format; profiles stop scoring it. */
        delete: operations["deleteCustomFormat"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/customformat/{id}/export": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** A custom format as upstream and the TRaSH guides write it, to be imported elsewhere. */
        get: operations["exportCustomFormat"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/delayprofile": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The delay profiles of a media type in their order, the default last. */
        get: operations["listDelayProfiles"];
        put?: never;
        /** Adds a delay profile, before the default one. It needs at least one tag. */
        post: operations["createDelayProfile"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/delayprofile/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One delay profile. */
        get: operations["getDelayProfile"];
        /** Changes a delay profile. The default one cannot be given tags. */
        put: operations["updateDelayProfile"];
        post?: never;
        /** Deletes a delay profile other than the default. */
        delete: operations["deleteDelayProfile"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/delayprofile/{id}/reorder": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Moves a delay profile in the order; the default stays last. */
        put: operations["reorderDelayProfile"];
        post?: never;
        delete?: never;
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
    "/download/grab": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Sends a release to a download client: the one given, or the one chosen by protocol,
         *     tags and priority. Refused in safe mode.
         */
        post: operations["grabRelease"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/downloadclient": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every download client, secrets masked. */
        get: operations["listDownloadClients"];
        put?: never;
        /**
         * Adds a download client. Its settings are checked, the client is not contacted; test it
         *     for that.
         */
        post: operations["createDownloadClient"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/downloadclient/kind": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every kind of download client, with the settings its form is built from. */
        get: operations["listDownloadClientKinds"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/downloadclient/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Tests settings for a new client against the client, without storing them. Only reading
         *     requests and the sign-in are sent, apart from creating a missing category, which is not
         *     done in safe mode.
         */
        post: operations["testDownloadClient"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/downloadclient/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One download client, secrets masked. */
        get: operations["getDownloadClient"];
        /**
         * Changes a download client. A secret sent as `********` keeps the stored one; the kind
         *     cannot change.
         */
        put: operations["updateDownloadClient"];
        post?: never;
        /** Removes a download client. Its downloads stay in the client. */
        delete: operations["deleteDownloadClient"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/downloadclient/{id}/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tests changed settings of a stored client; secrets sent as `********` are the stored ones. */
        post: operations["testStoredDownloadClient"];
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
    "/exclusions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The exclusions, by title. */
        get: operations["listImportListExclusions"];
        put?: never;
        /**
         * Excludes a title. A title that is excluded already is not added twice; the exclusion that
         *     is there is returned.
         */
        post: operations["createImportListExclusion"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/exclusions/bulk": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Excludes several titles. */
        post: operations["bulkCreateImportListExclusions"];
        /** Removes several exclusions; ids that do not exist are passed over. */
        delete: operations["bulkDeleteImportListExclusions"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/exclusions/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One exclusion. */
        get: operations["getImportListExclusion"];
        /** Changes an exclusion. */
        put: operations["updateImportListExclusion"];
        post?: never;
        /** Removes an exclusion; lists may add the title again. */
        delete: operations["deleteImportListExclusion"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/file/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One media file. */
        get: operations["getMediaFile"];
        put?: never;
        post?: never;
        /**
         * Deletes a media file from disk (into the recycle bin when one is set) and from the
         *     library.
         */
        delete: operations["deleteMediaFile"];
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
    "/history": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The history of searches and grabs, newest first. */
        get: operations["indexerHistory"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/history/indexer": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The newest history of one indexer. */
        get: operations["historyOfIndexer"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/history/since": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The history since a time, newest first (at most 10000 entries). */
        get: operations["indexerHistorySince"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/importlist": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every import list, secrets masked. */
        get: operations["listImportLists"];
        put?: never;
        /** Adds an import list. Its settings are checked, the list is not read; test it for that. */
        post: operations["createImportList"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/importlist/action/{name}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * An action of a list's settings form: `startAuth` and `finishAuth` of the kinds that sign
         *     in, `getProfiles`, `getTags` and `getRootFolders` of the Radarr kind.
         */
        post: operations["importListAction"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/importlist/bulk": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Changes several import lists at once; what is left out stays as it is. */
        put: operations["bulkUpdateImportLists"];
        post?: never;
        /** Removes several import lists. */
        delete: operations["bulkDeleteImportLists"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/importlist/movie": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The titles the enabled lists of a media type returned the last time they were read, each
         *     once, with whether the library has it and whether it is excluded.
         */
        get: operations["listImportListTitles"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/importlist/schema": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The kinds of import list, with the settings their forms are built from, and the media
         *     types that take lists.
         */
        get: operations["getImportListSchema"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/importlist/sync": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Reads the lists now: all that are due, or the one named. */
        post: operations["syncImportLists"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/importlist/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tests settings for a new list by reading the list, without storing anything. */
        post: operations["testImportList"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/importlist/testall": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tests every enabled list. */
        post: operations["testAllImportLists"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/importlist/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One import list, secrets masked. */
        get: operations["getImportList"];
        /**
         * Changes an import list. A secret sent as `********` keeps the stored one; the kind and the
         *     media type cannot change.
         */
        put: operations["updateImportList"];
        post?: never;
        /** Removes an import list and what it returned. Titles it added stay in the library. */
        delete: operations["deleteImportList"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/importlist/{id}/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tests changed settings of a stored list; secrets sent as `********` are the stored ones. */
        post: operations["testStoredImportList"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexer": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every indexer added, by name; or those a media type uses. */
        get: operations["listIndexers"];
        put?: never;
        /**
         * Adds an indexer.
         * @description Secret settings are never sent back: they come as `********`, and sending that back keeps
         *     the stored value.
         */
        post: operations["createIndexer"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexer/action/{name}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * An action of an indexer's settings form: `checkCaptcha` (the captcha of a site's login, as
         *     an image to read) or `getUrls` (the addresses the site can be reached at).
         */
        post: operations["indexerAction"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexer/bulk": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Changes several indexers at once. */
        put: operations["bulkUpdateIndexers"];
        post?: never;
        /** Deletes several indexers. */
        delete: operations["bulkDeleteIndexers"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexer/categories": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The standard categories every indexer's own are mapped onto. */
        get: operations["indexerCategories"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexer/schema": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Everything that can be added: every definition, and the Newznab and Torznab presets, with
         *     the settings each asks for.
         */
        get: operations["indexerSchema"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexer/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tests settings before they are saved: the indexer must answer a search with releases. */
        post: operations["testIndexer"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexer/testall": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tests every enabled indexer. */
        post: operations["testAllIndexers"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexer/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One indexer. */
        get: operations["getIndexer"];
        /** Changes an indexer. */
        put: operations["updateIndexer"];
        post?: never;
        /** Deletes an indexer and its history. */
        delete: operations["deleteIndexer"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexer/{id}/download": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Fetches a release's file through its indexer. A magnet link is answered with a redirect. */
        get: operations["downloadRelease"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexer/{id}/newznab": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * One indexer as a Newznab (Usenet) or Torznab (torrent) API: `t=caps` for its
         *     capabilities, `t=search`, `tvsearch`, `movie`, `music` or `book` to search it.
         */
        get: operations["indexerNewznab"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexer/{id}/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tests one saved indexer. */
        post: operations["testSavedIndexer"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexerproxy": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["listIndexerProxies"];
        put?: never;
        /** Adds a proxy. Indexers with a tag in common with it send their requests through it. */
        post: operations["createIndexerProxy"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexerproxy/action/{name}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * An action of a proxy's settings form. No proxy kind has one, so the answer is empty, as
         *     upstream's is.
         */
        post: operations["indexerProxyAction"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexerproxy/schema": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The proxies that can be added, with their settings. */
        get: operations["indexerProxySchema"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexerproxy/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Asks the proxy whether it is there. */
        post: operations["testIndexerProxy"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexerproxy/testall": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tests every saved proxy. */
        post: operations["testAllIndexerProxies"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexerproxy/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["getIndexerProxy"];
        put: operations["updateIndexerProxy"];
        post?: never;
        delete: operations["deleteIndexerProxy"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexerproxy/{id}/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tests one saved proxy with its stored settings. */
        post: operations["testSavedIndexerProxy"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexerstats": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** What the indexers did in a period: queries, grabs, failures and answer times. */
        get: operations["indexerStats"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/indexerstatus": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The indexers that are failing or left alone after failing. */
        get: operations["indexerStatuses"];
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
    "/manualimport": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The files of a folder or a download, each with the title it is likely of and what would
         *     keep it from being imported.
         */
        get: operations["manualImportCandidates"];
        put?: never;
        /** Imports files by hand, as chosen on the manual import screen. */
        post: operations["manualImport"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/media-history": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** What happened to the titles of the library, newest first unless `ascending`. */
        get: operations["listMediaHistory"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/media-history/since": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every record since a moment, oldest first. */
        get: operations["listMediaHistorySince"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/media-history/title/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The records of one title, newest first. */
        get: operations["listMediaHistoryOfTitle"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/media-history/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One record of the history. */
        get: operations["getMediaHistoryRecord"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/media-history/{id}/failed": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Marks the download a grab started as failed: it is removed from its client, the release is
         *     blocklisted and another release is searched for, as for any failed download. This can only
         *     be done while Mediarr still follows the download (it is in the queue); once it was
         *     imported or removed there is nothing left to fail, and the answer says so.
         */
        post: operations["markMediaHistoryFailed"];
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
    "/metadata/cache": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** What the cache holds, by provider and class, and the pictures kept. */
        get: operations["getMetadataCache"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/cache/purge": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Queues the removal of cached answers, and of the kept pictures when asked. */
        post: operations["purgeMetadataCache"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/cache/refresh": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Queues asking the providers again for cached answers: those past their time, or all of
         *     them. Each is asked with its validators, so an unchanged answer costs the provider little.
         */
        post: operations["refreshMetadataCache"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/consumer": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The writers there are for the media types in use, each with its settings and the fields
         *     they are edited with.
         */
        get: operations["listMetadataConsumers"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/consumer/schema": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** What each writer takes: its name, its fields and what they start as. */
        get: operations["getMetadataConsumerSchema"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/consumer/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One writer. */
        get: operations["getMetadataConsumer"];
        /**
         * Turns a writer on or off and changes its settings. Settings that are left out keep their
         *     values. Once the writer is on, the files of every title are brought up to date in the
         *     background.
         */
        put: operations["updateMetadataConsumer"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/image": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * A picture of a provider, served from the data directory: fetched once and kept, so that
         *     the browser never has to contact a provider.
         */
        get: operations["getMetadataImage"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/mediatype": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Every media type that has metadata, with the providers each of its lists can hold and
         *     the order it uses until the user sets one.
         */
        get: operations["listMetadataMediaTypes"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/provider": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every metadata provider, with what it can do and how it is doing. */
        get: operations["listMetadataProviders"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/provider/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One metadata provider. */
        get: operations["getMetadataProvider"];
        /**
         * Sets or clears the credentials of a provider, such as its API key.
         * @description The values are stored and used, never given out again: the provider shows only whether
         *     each is set. Setting a credential forgets that the provider refused the one before.
         */
        put: operations["setMetadataCredentials"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/provider/{id}/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Asks a provider for something small, past the cache, with the credentials that are set.
         * @description The answer says whether the provider accepted them; a provider that refuses its key is
         *     marked so until its key is changed or it answers again.
         */
        post: operations["testMetadataProvider"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/settings": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The settings of the gateway: the contact sent to providers that ask for one, how long to
         *     wait for a rate limit, the order of providers for each media type and the cache limits.
         */
        get: operations["getMetadataSettings"];
        /**
         * Changes the settings of the gateway, all at once.
         * @description Each order may name only providers that serve the media type and can do what the list is
         *     for; nothing is saved when any part is refused.
         */
        put: operations["putMetadataSettings"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/{mediaType}/album/{source}/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * One album with its releases, media and tracks. Only music has items that are looked up on
         *     their own.
         */
        get: operations["getMetadataAlbum"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/{mediaType}/artwork/{source}/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Pictures of a title, or of an item below it, from every artwork provider of the media type
         *     that can be asked, in the order of the settings.
         */
        get: operations["getMetadataArtwork"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/{mediaType}/credits/{source}/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The cast and crew of a title, from the first provider in the media type's order that
         *     lists any.
         */
        get: operations["getMetadataCredits"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/{mediaType}/lookup": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Finds a media type's titles by an identifier of some provider: the results of the first
         *     provider in the media type's order that can look such identifiers up and knows it.
         */
        get: operations["lookupMetadata"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/{mediaType}/mapping/{source}/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Scene numbering, scene names and anime mappings of a series, each from the first mapping
         *     provider of the media type that has them. A series nobody maps has empty lists.
         */
        get: operations["getMetadataMappings"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/{mediaType}/search": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Searches a media type's providers by words: the results of the first provider in the
         *     media type's order that has any.
         */
        get: operations["searchMetadata"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/metadata/{mediaType}/title/{source}/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * One title in full, put together from the media type's providers in its order.
         * @description The first provider that has the title gives every field it has; the providers after it
         *     fill only what is still empty, add identifiers, ratings and pictures, and fill in the
         *     episodes the first one has with what they know of the same season and number.
         */
        get: operations["getMetadataTitle"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/movie/editor": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Changes many movies at once: monitoring, profile, minimum availability, root folder, tags. */
        put: operations["editMovies"];
        post?: never;
        /** Deletes many movies at once. */
        delete: operations["deleteMovies"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/movie/import": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Takes in folders already on disk as movies of the library. */
        post: operations["importExistingMovies"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/movie/import/{rootFolderId}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The folders of a root folder that no movie uses, each with the films its name fits. */
        get: operations["movieImportCandidates"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/movie/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /**
         * Deletes a movie from the library, with its folders if asked, and keeps lists from adding it
         *     again if asked.
         */
        delete: operations["deleteMovie"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/movie/{id}/refresh": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Reads a movie from TMDB again, and rescans its folder when the media management settings
         *     say so.
         */
        post: operations["refreshMovie"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/naming": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The naming formats of a media type. */
        get: operations["getNaming"];
        /** Changes the naming formats of a media type. */
        put: operations["updateNaming"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/naming/preview": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** What names the given formats make of sample titles, before they are saved. */
        post: operations["previewNaming"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/naming/tokens": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every token the media type's formats can use, with an example of each. */
        get: operations["namingTokens"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/notification": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The notifications, with every secret shown as `********`. */
        get: operations["listNotifications"];
        put?: never;
        /** Adds a notification. */
        post: operations["createNotification"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/notification/action/{name}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Runs an action of a kind's form: asking the service for choices (the devices of a
         *     Pushbullet account, the servers of a Plex account) or a step of signing in.
         */
        post: operations["runNotificationAction"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/notification/kind": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Every kind of notification, with the settings its form is built from and the events it
         *     supports.
         */
        get: operations["listNotificationKinds"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/notification/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Sends a test message with settings that were not saved. */
        post: operations["testNotification"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/notification/testall": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tests every saved notification. */
        post: operations["testAllNotifications"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/notification/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["getNotification"];
        /** Changes a notification. A secret sent as `********` keeps its stored value. */
        put: operations["updateNotification"];
        post?: never;
        delete: operations["deleteNotification"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/notification/{id}/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Sends a test message with the settings of a saved notification, as changed in the form;
         *     a secret sent as `********` is the stored one.
         */
        post: operations["testStoredNotification"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/notification/{id}/testsaved": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Sends a test message with a notification as it is saved. */
        post: operations["testSavedNotification"];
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
    "/qualitydefinition": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The definitions of the media type's qualities. */
        get: operations["listQualityDefinitions"];
        /** Changes the titles and sizes of qualities; those not given stay as they are. */
        put: operations["updateQualityDefinitions"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/qualitydefinition/reset": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Puts every definition of the media type back to upstream's titles and sizes. */
        post: operations["resetQualityDefinitions"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/qualityprofile": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The quality profiles of a media type. */
        get: operations["listQualityProfiles"];
        put?: never;
        /** Adds a quality profile. */
        post: operations["createQualityProfile"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/qualityprofile/schema": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** A new profile of the media type as it starts out: every quality, none allowed. */
        get: operations["qualityProfileSchema"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/qualityprofile/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One quality profile. */
        get: operations["getQualityProfile"];
        /** Changes a quality profile. */
        put: operations["updateQualityProfile"];
        post?: never;
        /** Deletes a quality profile no version uses. */
        delete: operations["deleteQualityProfile"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/queue": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The downloads Mediarr follows that are not dealt with yet, oldest first. */
        get: operations["listQueue"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/queue/refresh": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Asks the clients about the downloads now instead of at the next scheduled time. */
        post: operations["refreshQueue"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/queue/status": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** How many entries the queue has, and how many have warnings or errors. */
        get: operations["getQueueStatus"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/queue/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /**
         * Removes an entry from the queue: from the client too unless `removeFromClient=false`,
         *     and blocklisted with `blocklist=true`.
         */
        delete: operations["removeFromQueue"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/queue/{id}/retry": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Tries an entry again: a blocked import is checked and imported again; for a failed
         *     download another release is searched for.
         */
        post: operations["retryQueueItem"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/release/catalog": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** What the media type's releases are described in. */
        get: operations["releaseCatalog"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/release/grab": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Sends a release a search found to a download client, whether or not it was approved.
         *     Refused in safe mode.
         */
        post: operations["grabFoundRelease"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/release/mediatype": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The media types that have quality profiles, custom formats and naming, and the kind of
         *     their releases.
         */
        get: operations["releaseMediaTypes"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/release/parse": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Reads a release title as the media type would: quality, languages, group, and what it is of. */
        get: operations["parseRelease"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/release/search": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Searches the indexers for releases of a title, or of some of its episodes or albums, and
         *     says of each whether it is wanted and why not; best first. Grabs nothing.
         */
        post: operations["searchReleases"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/release/search/automatic": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Searches for a title, or some of its episodes or albums, and grabs the best approved
         *     release of each. Refused in safe mode when there is something to grab.
         */
        post: operations["searchAndGrab"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/releaseprofile": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The release profiles of a media type. */
        get: operations["listReleaseProfiles"];
        put?: never;
        /** Adds a release profile. */
        post: operations["createReleaseProfile"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/releaseprofile/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One release profile. */
        get: operations["getReleaseProfile"];
        /** Changes a release profile. */
        put: operations["updateReleaseProfile"];
        post?: never;
        /** Deletes a release profile. */
        delete: operations["deleteReleaseProfile"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/remotepathmapping": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every remote path mapping. */
        get: operations["listRemotePathMappings"];
        put?: never;
        /** Adds a remote path mapping. The local path must exist. */
        post: operations["createRemotePathMapping"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/remotepathmapping/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One remote path mapping. */
        get: operations["getRemotePathMapping"];
        /** Changes a remote path mapping. */
        put: operations["updateRemotePathMapping"];
        post?: never;
        /** Removes a remote path mapping. */
        delete: operations["deleteRemotePathMapping"];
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
    "/search": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Searches indexers, as on the search page. */
        get: operations["search"];
        put?: never;
        /** Searches indexers with every parameter a search can have. */
        post: operations["searchWith"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/search/grab": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Sends a release found by a search to a download client. The file is fetched through its
         *     indexer. Refused in safe mode.
         */
        post: operations["grabSearchRelease"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/search/grab/bulk": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Sends several releases found by a search to download clients, one after the other. Each
         *     is answered on its own: one that fails does not stop the others.
         */
        post: operations["grabSearchReleases"];
        delete?: never;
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
    "/stats/{mediaType}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The statistics of every title of a media type: files, size on disk, release groups. */
        get: operations["titleStats"];
        put?: never;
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
    "/title/from-source": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Adds a title from what a metadata provider knows of it: its name, year, pictures and ids
         *     come from the provider, the folder from the naming settings unless one is given.
         */
        post: operations["addTitleFromSource"];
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
    "/title/{id}/files": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The media files of a title, across its versions. */
        get: operations["listTitleFiles"];
        put?: never;
        post?: never;
        delete?: never;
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
    "/title/{id}/rename": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Which files of a title the naming settings would rename, and to what. */
        get: operations["previewRename"];
        put?: never;
        /** Renames files of a title as the naming settings say. */
        post: operations["renameFiles"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/title/{id}/rescan": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Reads a title's folders again: new files are taken in, missing ones forgotten. */
        post: operations["rescanTitle"];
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
    "/wanted/cutoff": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Titles or items whose files have not reached the cutoff of their quality profile. */
        get: operations["wantedCutoffUnmet"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/wanted/missing": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Titles or items that are monitored, available and have no file. */
        get: operations["wantedMissing"];
        put?: never;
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
         * @description A title to add from what a metadata provider knows of it: the "add" of every media type,
         *     which import lists, collections, requests and people use alike.
         */
        AddFromSource: {
            mediaType: string;
            /** @description The provider the identifier is of: `tmdb`, `imdb`, `tvdb`, `musicbrainz`. */
            source: string;
            id: string;
            /** Format: int64 */
            rootFolderId: number;
            /**
             * Format: int64
             * @description The quality profile of the first version; the media type's first when left out.
             */
            profileId?: number | null;
            monitored?: boolean;
            /** @description Settings of the first version (`versionFields` of the media type). */
            versionData?: unknown;
            /** @description The name of the first version; the media type's usual one when left out. */
            versionName?: string | null;
            /** @description The folder inside the root folder; built from the naming settings when left out. */
            folder?: string | null;
            tags?: number[];
            /** @description Look for releases right after adding. */
            search?: boolean;
            /** @description What else the media type takes when adding, such as what to monitor. */
            options?: unknown;
        };
        /** @description An album: what MusicBrainz calls a release group, with its editions. */
        Album: {
            /** @description Identifiers of the album by scheme; `musicbrainz` is the release group. */
            ids: components["schemas"]["BTreeMap"];
            title: string;
            disambiguation: string | null;
            /** @description The primary type, for example `Album`, `Single` or `EP`. */
            kind: string | null;
            secondaryTypes: string[];
            /** @description Date of the first release, as far as it is known. */
            releaseDate: string | null;
            overview: string | null;
            genres: string[];
            ratings: components["schemas"]["Rating"][];
            links: components["schemas"]["Link"][];
            images: components["schemas"]["Image"][];
            artists: components["schemas"]["ArtistCredit"][];
            /** @description The editions with their media and tracks. Empty in the list of an artist's albums. */
            releases: components["schemas"]["Release"][];
            sources: string[];
        };
        /** @description One album with its releases. */
        AlbumAnswer: {
            album: components["schemas"]["Album"];
            freshness: components["schemas"]["Freshness"];
        };
        /** @description Another name a title goes by. */
        AlternateTitle: {
            title: string;
            /** @description ISO 639 code of the language of the name. */
            language: string | null;
            /** @description ISO 3166 code of the country where the name is used. */
            country: string | null;
            /** @description What the provider calls this kind of name, for example `working title`. */
            kind: string | null;
            /**
             * Format: int32
             * @description The season the name applies to, when it is the name of one season only.
             */
            season: number | null;
            source: string;
        };
        /** @description One anime as AniDB counts them, and where it is found elsewhere. */
        AnimeEntry: {
            /** Format: int64 */
            anidb: number;
            name: string | null;
            /** Format: int64 */
            tvdb: number | null;
            /** @description What the anime is when it is not a series with a TVDB identifier, for example `movie` or `OVA`. */
            tvdbKind: string | null;
            /**
             * Format: int32
             * @description The TVDB season this anime is; none with `absolute`.
             */
            tvdbSeason: number | null;
            /** @description The anime is numbered across seasons, without season numbers. */
            absolute: boolean;
            /**
             * Format: int32
             * @description Added to an AniDB episode number to get the TVDB one.
             */
            episodeOffset: number;
            /** Format: int64 */
            tmdbSeries: number | null;
            /** Format: int32 */
            tmdbSeason: number | null;
            /** Format: int32 */
            tmdbOffset: number;
            tmdbMovies: number[];
            imdb: string[];
            mappings: components["schemas"]["AnimeSeasonMap"][];
        };
        /** @description Which episodes of another numbering one episode of an anime corresponds to. */
        AnimeEpisodeMap: {
            /** Format: int32 */
            anidb: number;
            /** @description The episodes it corresponds to; empty when it has no counterpart. */
            others: number[];
        };
        /** @description How one season of an anime maps to a season elsewhere. */
        AnimeSeasonMap: {
            /** Format: int32 */
            anidbSeason: number;
            /** Format: int32 */
            tvdbSeason: number | null;
            /** Format: int32 */
            tmdbSeason: number | null;
            /**
             * Format: int32
             * @description First and last episode the offset applies to.
             */
            start: number | null;
            /** Format: int32 */
            end: number | null;
            /** Format: int32 */
            offset: number | null;
            episodes: components["schemas"]["AnimeEpisodeMap"][];
        };
        /**
         * @description The kinds of announcement, each of which a notification can be set to send.
         * @enum {string}
         */
        AnnouncementKind: "grab" | "download" | "upgrade" | "rename" | "titleAdded" | "titleDelete" | "fileDelete" | "fileDeleteForUpgrade" | "healthIssue" | "healthRestored" | "applicationUpdate" | "manualInteractionRequired";
        /** @description Which kinds of search an indexer takes part in. */
        AppProfile: {
            /** Format: int64 */
            id: number;
            name: string;
            enableRss: boolean;
            enableAutomaticSearch: boolean;
            enableInteractiveSearch: boolean;
            /** Format: int32 */
            minimumSeeders: number;
        };
        AppProfileInput: {
            name: string;
            enableRss?: boolean;
            enableAutomaticSearch?: boolean;
            enableInteractiveSearch?: boolean;
            /** Format: int32 */
            minimumSeeders?: number;
        };
        /** @description Which titles to apply the rules to. */
        ApplyAutoTags: {
            /**
             * @description Titles to apply the rules to. Empty: all titles of `mediaType`, or of every media
             *     type when that is not given either.
             * @default []
             */
            titleIds: number[];
            /** @default null */
            mediaType: string | null;
        };
        /**
         * Format: binary
         * @description A backup archive: the bytes of a zip file, as they are.
         */
        Archive: string;
        /** @description An artist with the list of their albums. */
        Artist: {
            ids: components["schemas"]["BTreeMap"];
            name: string;
            sortName: string | null;
            disambiguation: string | null;
            /** @description `Person`, `Group` and the like. */
            kind: string | null;
            gender: string | null;
            country: string | null;
            area: string | null;
            begin: string | null;
            end: string | null;
            ended: boolean;
            overview: string | null;
            genres: string[];
            ratings: components["schemas"]["Rating"][];
            aliases: components["schemas"]["AlternateTitle"][];
            links: components["schemas"]["Link"][];
            images: components["schemas"]["Image"][];
            albums: components["schemas"]["Album"][];
            sources: string[];
        };
        /** @description One of the artists a release is credited to. */
        ArtistCredit: {
            ids: components["schemas"]["BTreeMap"];
            /** @description The name as it is written on the release. */
            name: string;
            /** @description What follows the name when several artists are credited, for example ` & `. */
            joinPhrase: string;
        };
        /** @description Pictures of a title or an item. */
        ArtworkAnswer: {
            /** @description Each with the address of its provider and the address it is served at here (`local`). */
            images: components["schemas"]["Image"][];
            freshness: components["schemas"]["Freshness"];
        };
        /** @description A rule. */
        AutoTag: {
            /** Format: int64 */
            id: number;
            name: string;
            removeTagsAutomatically: boolean;
            tags: number[];
            specifications: components["schemas"]["AutoTagSpecification"][];
        };
        /**
         * @description What a condition looks at.
         * @enum {string}
         */
        AutoTagCondition: "GenreSpecification" | "KeywordSpecification" | "MonitoredSpecification" | "OriginalLanguageSpecification" | "QualityProfileSpecification" | "RootFolderSpecification" | "RuntimeSpecification" | "StatusSpecification" | "StudioSpecification" | "TagSpecification" | "YearSpecification";
        /** @description A kind of condition, for the form that edits rules. */
        AutoTagConditionSchema: {
            implementation: components["schemas"]["AutoTagCondition"];
            label: string;
            /** @description `texts`, `ids`, `paths`, `range` or `none`. */
            valueKind: string;
        };
        /** @description A rule to save. */
        AutoTagInput: {
            name: string;
            removeTagsAutomatically?: boolean;
            tags: number[];
            specifications: components["schemas"]["AutoTagSpecification"][];
        };
        /** @description One condition of a rule. */
        AutoTagSpecification: {
            name: string;
            implementation: components["schemas"]["AutoTagCondition"];
            /** @description The condition is met when what it describes is not the case. */
            negate?: boolean;
            /** @description The condition must be met; of those that need not be, one must. */
            required?: boolean;
            /** @description What it compares with, as `implementation`'s kind of value says. */
            value?: unknown;
        };
        /** @description How many titles the rules changed. */
        AutoTagsApplied: {
            /**
             * Format: int64
             * @description Titles whose tags changed.
             */
            changed: number;
            /**
             * Format: int64
             * @description Titles the rules were applied to.
             */
            checked: number;
        };
        /** @description What an automatic search did. */
        AutomaticSearchResult: {
            /** @description Releases the indexers returned. */
            found: number;
            /** @description Releases the engine approved. */
            approved: number;
            /** @description Titles of the releases sent to a download client. */
            grabbed: string[];
            /** @description Releases that were approved but could not be sent, with why. */
            failed: string[];
        };
        BTreeMap: {
            [key: string]: string;
        };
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
        /** @description One blocked release. */
        BlocklistItem: {
            /** Format: int64 */
            id: number;
            mediaType: string | null;
            /** Format: int64 */
            titleId: number | null;
            /** @description The name of the title, when it is still in the library. */
            titleName: string | null;
            /** Format: int64 */
            versionId: number | null;
            itemIds: number[];
            sourceTitle: string;
            quality: string | null;
            languages: string[];
            /** Format: int64 */
            size: number | null;
            protocol: components["schemas"]["DownloadProtocol"];
            indexer: string | null;
            indexerFlags: string[];
            /** Format: date-time */
            publishedAt: string | null;
            /** Format: date-time */
            blockedAt: string;
            /** @description Why it was blocked. */
            message: string | null;
            torrentInfoHash: string | null;
            downloadClient: string | null;
        };
        /** @description Which entries to remove. */
        BlocklistRemoval: {
            ids: number[];
        };
        /** @description How many entries were removed. */
        BlocklistRemoved: {
            /** Format: int64 */
            removed: number;
        };
        /** @description A change to several indexers. */
        BulkChange: {
            ids: number[];
            enable?: boolean | null;
            /** Format: int32 */
            priority?: number | null;
            /** Format: int64 */
            appProfileId?: number | null;
            tags?: number[] | null;
            applyTags?: components["schemas"]["TagChange"];
        };
        /** @description How much the cache may hold. */
        CacheLimits: {
            /**
             * Format: int32
             * @description The most megabytes of answers kept; the least recently used go first.
             */
            maxMegabytes: number;
            /**
             * Format: int32
             * @description How many days an answer is kept after it went out of date, to be served when its
             *     provider cannot be asked.
             */
            keepStaleDays: number;
            /**
             * Format: int32
             * @description The most megabytes of pictures kept.
             */
            imageMaxMegabytes: number;
            /**
             * Format: int32
             * @description How many days a picture is kept after it was last asked for.
             */
            imageKeepDays: number;
        };
        /** @description What the cache holds. */
        CacheStatistics: {
            /** @description Answers kept, by provider and class. */
            classes: components["schemas"]["ClassStatistics"][];
            /** Format: int64 */
            entries: number;
            /** Format: int64 */
            bytes: number;
            /**
             * Format: int64
             * @description Pictures kept in the data directory.
             */
            images: number;
            /**
             * Format: int64
             * @description Bytes of those pictures, with their resized copies.
             */
            imageBytes: number;
            limits: components["schemas"]["CacheLimits"];
        };
        /**
         * @description A date of a title or of its items that the calendar shows, and that decides when a
         *     monitored title or item is wanted.
         */
        CalendarDate: {
            /** @description The key of a date field: of the title's data, or of the data of items of `itemKind`. */
            key: string;
            /** @description What the date is called on the calendar, for example `In cinemas`. */
            label: string;
            /** @description The kind of item whose data holds the date; none for the title's own data. */
            itemKind: string | null;
        };
        /** @description Something coming out, for the calendar. */
        CalendarEntry: {
            mediaType: string;
            /** Format: int64 */
            titleId: number;
            titleName: string;
            /** Format: int32 */
            year: number | null;
            /** @description The kind of date: `inCinemas`, `airDate`... */
            dateKey: string;
            dateLabel: string;
            /** @description `yyyy-MM-dd`, or a whole time when the source gives one. */
            date: string;
            item: components["schemas"]["Item"] | null;
            monitored: boolean;
            hasFile: boolean;
            overview: string | null;
            /** @description The poster of the title, when one is known. */
            poster: string | null;
            tags: number[];
        };
        /** @description The bytes of an iCalendar feed. */
        CalendarFeed: string;
        Cancelled: {
            /** @description Whether a restore was waiting. */
            cancelled: boolean;
        };
        /** @description What an indexer can search for, as the interface shows it. */
        CapabilitiesResource: {
            /** Format: int32 */
            limitsMax?: number | null;
            /** Format: int32 */
            limitsDefault?: number | null;
            supportsRawSearch: boolean;
            searchParams: components["schemas"]["SearchParam"][];
            tvSearchParams: components["schemas"]["SearchParam"][];
            movieSearchParams: components["schemas"]["SearchParam"][];
            musicSearchParams: components["schemas"]["SearchParam"][];
            bookSearchParams: components["schemas"]["SearchParam"][];
            categories: components["schemas"]["Category"][];
        };
        /**
         * @description What a provider can do.
         * @enum {string}
         */
        Capability: "search" | "lookup" | "details" | "credits" | "artwork" | "crossReferences" | "sceneMappings" | "animeMappings";
        /** @description A source a custom format can name, with the number it is stored as. */
        CatalogOption: {
            /** Format: int32 */
            value: number;
            name: string;
        };
        /** @description A category: a standard one, or one of an indexer's own (id 100000 and above). */
        Category: {
            /** Format: int32 */
            id: number;
            name: string;
            description?: string | null;
            subCategories?: components["schemas"]["Category"][];
        };
        /** @description The age rating of a title in one country. */
        Certification: {
            country: string;
            rating: string;
        };
        /** @description One choice of a setting that takes one of a fixed set of values. */
        Choice: {
            /** @description What is stored. */
            value: string;
            /** @description What is shown. */
            label: string;
        };
        /**
         * @description What kind of answer a request gives; decides how long the answer is kept.
         * @enum {string}
         */
        Class: "search" | "details" | "children" | "artwork" | "crossReference" | "sceneMapping" | "animeList";
        /** @description What the cache holds for one provider and class. */
        ClassStatistics: {
            provider: string;
            class: string;
            /**
             * Format: int64
             * @description Answers kept, including the ones that say "not found".
             */
            entries: number;
            /**
             * Format: int64
             * @description Of those, the ones that say "not found".
             */
            notFound: number;
            /**
             * Format: int64
             * @description Of those, the ones past their time.
             */
            expired: number;
            /** Format: int64 */
            bytes: number;
        };
        /**
         * @description What to do with titles in the library that no list returns any more (upstream
         *     `CleanLibraryLevel`).
         * @enum {string}
         */
        CleanLibraryLevel: "disabled" | "logOnly" | "keepAndUnmonitor" | "removeAndKeep" | "removeAndDelete";
        Cleared: {
            /**
             * Format: int64
             * @description How many records were deleted.
             */
            removed: number;
        };
        /** @description One setting of a download client, as the interface should offer it. */
        ClientField: {
            /** @description Name of the property in the settings object. */
            key: string;
            label: string;
            /** @description A sentence or two for whoever fills it in. */
            help: string;
            /** @description What kind of value a field takes. */
            kind: {
                /** @enum {string} */
                type: "text";
            } | {
                /** @enum {string} */
                type: "password";
            } | {
                /** Format: int64 */
                min: number;
                /** Format: int64 */
                max: number;
                /** @enum {string} */
                type: "number";
            } | {
                /** Format: double */
                min: number;
                /** Format: double */
                max: number;
                /** @enum {string} */
                type: "decimal";
            } | {
                /** @enum {string} */
                type: "checkbox";
            } | {
                options: components["schemas"]["ClientFieldOption"][];
                /** @enum {string} */
                type: "select";
            } | {
                /** @enum {string} */
                type: "path";
            } | {
                /** @enum {string} */
                type: "textList";
            };
            /**
             * @description The value until it is changed. For a per-media-type field, an object with a value
             *     for each scope.
             */
            default: unknown;
            /** @description Shown only to those who ask for every setting. */
            advanced: boolean;
            /** @description Holds one value per scope (see the module documentation). */
            perMedia: boolean;
            /** @description Must not be left empty. */
            required: boolean;
            /** @description Shown in the empty control as an example. */
            placeholder: string | null;
            /** @description What the number counts, for example `minutes`. */
            unit: string | null;
        };
        /** @description One choice of a field that takes one of a fixed set of values. */
        ClientFieldOption: {
            value: string;
            label: string;
        };
        /** @description One media type, or [`OTHER`], as a per-media-type field knows it. */
        ClientScope: {
            /** @description The media type's id, or `other`. */
            id: string;
            /** @description What the interface calls it. */
            label: string;
            /** @description The category a client files this media type's downloads under unless told otherwise. */
            defaultCategory: string;
        };
        /** @description A film of a collection. */
        CollectionMovie: {
            /**
             * Format: int64
             * @default 0
             */
            tmdbId: number;
            /** @default  */
            title: string;
            /**
             * Format: int32
             * @default null
             */
            year: number | null;
            /** @default null */
            overview: string | null;
            /** @default null */
            poster: string | null;
            /** @default null */
            fanart: string | null;
            /**
             * @description `yyyy-MM-dd`.
             * @default null
             */
            releaseDate: string | null;
            /**
             * Format: int64
             * @description The id of the film in the library, when it is there.
             * @default null
             */
            titleId: number | null;
            /**
             * @description It has a file in the library.
             * @default false
             */
            hasFile: boolean;
        };
        /** @description The collection a film belongs to. */
        CollectionRef: {
            ids: components["schemas"]["BTreeMap"];
            title: string;
            images: components["schemas"]["Image"][];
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
        /** @description A network, studio or production company. */
        Company: {
            name: string;
            country: string | null;
            /** @description `network`, `studio` or `production`. */
            kind: string;
            ids: components["schemas"]["BTreeMap"];
        };
        /**
         * @description What an archive holds of the configuration file.
         * @enum {string}
         */
        ConfigCopy: "unstated" | "absent" | "secretsRemoved" | "leftOut";
        /** @description One credential of a provider, as far as anyone outside the gateway may know it. */
        CredentialStatus: {
            name: string;
            label: string;
            required: boolean;
            /** @description Whether the user has entered a value. The value itself is never given out. */
            isSet: boolean;
        };
        /** @description New values for some credentials of a provider. */
        CredentialsChange: {
            /**
             * @description By the name of the credential (`credentials[].name` of the provider): the new value,
             *     or `null` or an empty text to clear it. Credentials left out stay as they are.
             */
            credentials: {
                [key: string]: string | null;
            };
        };
        /** @description A person's part in a title. */
        Credit: {
            kind: components["schemas"]["CreditKind"];
            name: string;
            character: string | null;
            job: string | null;
            department: string | null;
            /**
             * Format: int32
             * @description Position in the billing; lower comes first.
             */
            order: number | null;
            ids: components["schemas"]["BTreeMap"];
            images: components["schemas"]["Image"][];
        };
        /**
         * @description Whether a person appears in a title or worked on it.
         * @enum {string}
         */
        CreditKind: "cast" | "crew";
        /** @description The people of a title. */
        CreditsAnswer: {
            credits: components["schemas"]["Credit"][];
            freshness: components["schemas"]["Freshness"];
        };
        /** @description A saved filter. */
        CustomFilter: {
            /** Format: int64 */
            id: number;
            /** @description The list it filters, for example `library:movie` or `history`. */
            screen: string;
            label: string;
            filters: components["schemas"]["FilterCondition"][];
        };
        /** @description A filter to save. */
        CustomFilterInput: {
            screen: string;
            label: string;
            filters: components["schemas"]["FilterCondition"][];
        };
        /** @description A custom format of one media type. */
        CustomFormat: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            name: string;
            /** @description Whether the `{Custom Formats}` naming token includes this format. */
            includeCustomFormatWhenRenaming: boolean;
            specifications: components["schemas"]["CustomFormatSpecification"][];
        };
        /**
         * @description What a condition looks at, with its settings. Written as upstream exports formats:
         *     `"implementation": "ReleaseTitleSpecification", "fields": { "value": "..." }`.
         */
        CustomFormatCondition: {
            /** @description The release title matches a regular expression. */
            fields: components["schemas"]["PatternField"];
            /** @enum {string} */
            implementation: "ReleaseTitleSpecification";
        } | {
            /** @description The edition of a film matches a regular expression. */
            fields: components["schemas"]["PatternField"];
            /** @enum {string} */
            implementation: "EditionSpecification";
        } | {
            /** @description The release is in a language (or, with `exceptLanguage`, in any other). */
            fields: components["schemas"]["LanguageField"];
            /** @enum {string} */
            implementation: "LanguageSpecification";
        } | {
            /** @description The indexer put this flag on the release. */
            fields: components["schemas"]["NumberField"];
            /** @enum {string} */
            implementation: "IndexerFlagSpecification";
        } | {
            /** @description The quality's source is this one (the kind's upstream number). */
            fields: components["schemas"]["NumberField"];
            /** @enum {string} */
            implementation: "SourceSpecification";
        } | {
            /** @description The quality's resolution is this one. */
            fields: components["schemas"]["NumberField"];
            /** @enum {string} */
            implementation: "ResolutionSpecification";
        } | {
            /** @description The quality's modifier is this one. */
            fields: components["schemas"]["NumberField"];
            /** @enum {string} */
            implementation: "QualityModifierSpecification";
        } | {
            /** @description The size lies between the two, in gigabytes. */
            fields: components["schemas"]["RangeField"];
            /** @enum {string} */
            implementation: "SizeSpecification";
        } | {
            /** @description The release group matches a regular expression. */
            fields: components["schemas"]["PatternField"];
            /** @enum {string} */
            implementation: "ReleaseGroupSpecification";
        } | {
            /** @description The film's year lies between the two. */
            fields: components["schemas"]["YearField"];
            /** @enum {string} */
            implementation: "YearSpecification";
        } | {
            /** @description The release is a single episode, several, or a season pack. */
            fields: components["schemas"]["NumberField"];
            /** @enum {string} */
            implementation: "ReleaseTypeSpecification";
        };
        /** @description One field of a condition. */
        CustomFormatConditionField: {
            /** @description The key of the field in the condition's `fields`. */
            name: string;
            label: string;
            type: components["schemas"]["CustomFormatFieldType"];
            unit: string | null;
            helpText: string | null;
            /** @description The choices of a select field. */
            options: components["schemas"]["CustomFormatConditionOption"][];
        };
        /** @description One choice of a select field. */
        CustomFormatConditionOption: {
            /** Format: int32 */
            value: number;
            name: string;
            /** @description A divider follows this choice in the list. */
            dividerAfter: boolean;
        };
        /** @description One implementation of a condition, with its fields. */
        CustomFormatConditionSchema: {
            /** @description Upstream's name, as conditions are stored and exported with. */
            implementation: string;
            label: string;
            fields: components["schemas"]["CustomFormatConditionField"][];
        };
        /**
         * @description How a field is edited.
         * @enum {string}
         */
        CustomFormatFieldType: "text" | "regex" | "number" | "select" | "checkbox";
        /** @description Ids of custom formats. */
        CustomFormatIds: {
            ids: number[];
        };
        /** @description What is sent to create or change a custom format. */
        CustomFormatInput: {
            name: string;
            includeCustomFormatWhenRenaming?: boolean;
            specifications: components["schemas"]["CustomFormatSpecification"][];
        };
        /** @description One condition of a custom format. */
        CustomFormatSpecification: components["schemas"]["CustomFormatCondition"] & {
            name: string;
            /** @description The condition holds when it does not match. */
            negate?: boolean;
            /**
             * @description The format matches only when this condition holds. Of the conditions that are not
             *     required, at least one of each implementation must hold.
             */
            required?: boolean;
        };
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
        /** @description A release to decide on, mapped to the title. */
        DecisionCandidate: {
            release: components["schemas"]["IndexerRelease"];
            indexer: components["schemas"]["DecisionIndexer"];
            protocol: components["schemas"]["Protocol"];
            parsed: components["schemas"]["ParsedRelease"];
            /** @description The languages the release is in, after the indexer's word and the title's language. */
            languages: components["schemas"]["ReleaseLanguage"][];
            /** @description The items of the title the release holds. */
            itemIds: number[];
            /** @description The container the indexer named (`iso`, `m2ts`, ...). */
            container?: string | null;
            sceneMapping?: components["schemas"]["DecisionSceneMapping"] | null;
            /** @description The custom formats it matches, by name. */
            formats: components["schemas"]["CustomFormat"][];
            /**
             * Format: int32
             * @description Their score in the profile.
             */
            formatScore: number;
        };
        /** @description The indexer a release came from, with the settings the rules read. */
        DecisionIndexer: {
            /** Format: int64 */
            id: number;
            name: string;
            /**
             * Format: int32
             * @description Lower is preferred.
             */
            priority: number;
            tags: number[];
            /** Format: int32 */
            minimumSeeders?: number | null;
            /** @description Upstream flag bits of which a release needs at least one. */
            requiredFlags: number[];
            /**
             * Format: int32
             * @description Days before an album's release date a release may be grabbed.
             */
            earlyReleaseLimit?: number | null;
            /**
             * Format: int32
             * @description Days after which a season's episodes are only taken as a season pack; 0 turns it off.
             */
            seasonSearchMaximumSingleEpisodeAge: number;
            /**
             * Format: date-time
             * @description The indexer is failing and is not used until then.
             */
            blockedTill?: string | null;
        };
        /** @description A release with what the engine decided. */
        DecisionOutcome: {
            candidate: components["schemas"]["DecisionCandidate"];
            rejections: components["schemas"]["DecisionRejection"][];
        };
        /** @description Why a release is not wanted. */
        DecisionRejection: {
            reason: string;
            kind: components["schemas"]["DecisionRejectionKind"];
            /** @description The rule that rejected it, as upstream names its specification. */
            spec: string;
            /** @description Upstream's reason code (`DownloadRejectionReason`). */
            code: string;
        };
        /**
         * @description Whether a rejected release may be taken later (upstream's `RejectionType`).
         * @enum {string}
         */
        DecisionRejectionKind: "permanent" | "temporary";
        /** @description Where a series' numbering in a release came from. */
        DecisionSceneMapping: {
            /** @description `scene`, `tvdb`, `mixed` or `unknown`, possibly with `:` and a type. */
            origin: string;
            comment?: string | null;
        };
        /** @description What makes a release acceptable beyond its profile, and how releases are ranked. */
        DecisionSettings: {
            /**
             * Format: int32
             * @description Usenet releases younger than this many minutes are not grabbed yet; 0 turns it off.
             * @default 0
             */
            minimumAge: number;
            /**
             * Format: int32
             * @description Usenet releases older than this many days are not grabbed; 0 turns it off.
             * @default 0
             */
            retention: number;
            /**
             * Format: int64
             * @description Releases larger than this many megabytes are not grabbed; 0 turns it off.
             * @default 0
             */
            maximumSize: number;
            /**
             * @description Whether propers and repacks are preferred and taken as upgrades.
             * @default preferAndUpgrade
             */
            downloadPropersAndRepacks: components["schemas"]["ProperDownloadType"];
            /**
             * @description Rank releases with indexer flags such as freeleech or internal higher.
             * @default false
             */
            preferIndexerFlags: boolean;
            /**
             * Format: int32
             * @description Days after a film's minimum availability before it is searched for and grabbed
             *     automatically; may be negative.
             * @default 0
             */
            availabilityDelay: number;
            /**
             * @description Grab releases with hardcoded subtitles.
             * @default false
             */
            allowHardcodedSubs: boolean;
            /**
             * @description Hardcoded subtitles that are accepted when others are not: tags such as `NLSUB`,
             *     separated by commas.
             * @default
             */
            whitelistedHardcodedSubs: string;
            /**
             * @description Do not check that the library has room for a release before grabbing it.
             * @default false
             */
            skipFreeSpaceCheck: boolean;
            /**
             * Format: int64
             * @description Megabytes that must stay free on the library's disk after a release is imported.
             * @default 100
             */
            minimumFreeSpace: number;
            /**
             * @description Files that went missing from disk unmonitor what they held, so RSS does not grab it again.
             * @default false
             */
            autoUnmonitorPreviouslyDownloaded: boolean;
        };
        /**
         * @description How long to wait before grabbing, by protocol, for the titles with a tag in common with it.
         *     The profile without tags is the default and always exists.
         */
        DelayProfile: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            enableUsenet: boolean;
            enableTorrent: boolean;
            preferredProtocol: components["schemas"]["Protocol"];
            /**
             * Format: int32
             * @description Minutes to wait after a usenet release appears.
             */
            usenetDelay: number;
            /**
             * Format: int32
             * @description Minutes to wait after a torrent release appears.
             */
            torrentDelay: number;
            /**
             * Format: int32
             * @description Its place among the delay profiles: the first that applies to a title is used.
             */
            order: number;
            /** @description No wait when the release is of the profile's best allowed quality. */
            bypassIfHighestQuality: boolean;
            /** @description No wait when the release's custom format score reaches `minimumCustomFormatScore`. */
            bypassIfAboveCustomFormatScore: boolean;
            /** Format: int32 */
            minimumCustomFormatScore: number;
            tags: number[];
        };
        /** @description What is sent to create or change a delay profile. */
        DelayProfileInput: {
            enableUsenet?: boolean;
            enableTorrent?: boolean;
            preferredProtocol: components["schemas"]["Protocol"];
            /** Format: int32 */
            usenetDelay?: number;
            /** Format: int32 */
            torrentDelay?: number;
            bypassIfHighestQuality?: boolean;
            bypassIfAboveCustomFormatScore?: boolean;
            /** Format: int32 */
            minimumCustomFormatScore?: number;
            tags?: number[];
        };
        /**
         * @description How a part of a quality was found.
         * @enum {string}
         */
        DetectionSource: "unknown" | "name" | "extension" | "mediaInfo";
        /** @description Free space of one filesystem in use by the application. */
        DiskSpace: {
            path: string;
            label: string;
            /** Format: int64 */
            freeSpace: number;
            /** Format: int64 */
            totalSpace: number;
        };
        /** @description How a client has been doing. */
        DownloadClientHealth: {
            /**
             * Format: date-time
             * @description When it started failing, when it is failing.
             */
            failingSince: string | null;
            /** Format: date-time */
            lastFailure: string | null;
            /**
             * Format: date-time
             * @description Until when it is left alone.
             */
            disabledTill: string | null;
            lastError: string | null;
        };
        /** @description A download client as it is added or changed. */
        DownloadClientInput: {
            name: string;
            /** @description The kind's id, for example `qbittorrent`. Cannot be changed later. */
            implementation: string;
            enable?: boolean;
            /** Format: int32 */
            priority?: number;
            removeCompletedDownloads?: boolean;
            removeFailedDownloads?: boolean;
            /**
             * @description Settings by field key; left-out fields get their default, and a secret sent as
             *     `********` keeps the stored one.
             */
            settings?: unknown;
            tags?: number[];
        };
        /** @description A kind of download client, as the interface offers it. */
        DownloadClientKind: {
            /** @description Stored with every client of this kind. */
            id: string;
            name: string;
            protocol: components["schemas"]["DownloadProtocol"];
            description: string;
            /** @description The client's own site. */
            infoUrl: string;
            fields: components["schemas"]["ClientField"][];
            /** @description The media types per-media-type fields have a value for, and other grabs. */
            scopes: components["schemas"]["ClientScope"][];
        };
        /** @description The result of testing a client's settings. */
        DownloadClientTest: {
            /** @description Nothing but warnings, if anything, was found. */
            ok: boolean;
            failures: components["schemas"]["TestFailure"][];
        };
        /** @description A download client, as the API gives it out: secrets masked. */
        DownloadClientView: {
            /** Format: int64 */
            id: number;
            name: string;
            /** @description The kind's id. */
            implementation: string;
            /** @description The kind's name. */
            implementationName: string;
            protocol: components["schemas"]["DownloadProtocol"];
            enable: boolean;
            /**
             * Format: int32
             * @description 1 to 50; clients with a lower number are used first, those with the same take turns.
             */
            priority: number;
            /** @description Remove downloads from the client once they are imported and done seeding. */
            removeCompletedDownloads: boolean;
            /** @description Remove failed downloads from the client. */
            removeFailedDownloads: boolean;
            /** @description The settings, with every secret that is set shown as `********`. */
            settings: unknown;
            tags: number[];
            health: components["schemas"]["DownloadClientHealth"];
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
        };
        /** @description How finished and failed downloads are handled. */
        DownloadHandling: {
            /**
             * @description Import finished downloads from the clients by themselves. Off, they wait for a person.
             * @default true
             */
            enableCompletedDownloadHandling: boolean;
            /**
             * @description When a download fails, search for another release of the same thing.
             * @default true
             */
            autoRedownloadFailed: boolean;
            /**
             * @description Also when the failed release was picked by a person from search results.
             * @default true
             */
            autoRedownloadFailedFromInteractiveSearch: boolean;
            /**
             * @description Import torrents by hard link instead of copying, where the folders are on one file
             *     system, so that the download can keep seeding without taking space twice.
             * @default true
             */
            useHardlinks: boolean;
            /**
             * @description Names of folders that blackhole clients and others leave while they are still working
             *     on a download (unpacking, verifying). Downloads in such a folder are not imported yet.
             * @default _UNPACK_|_FAILED_
             */
            downloadClientWorkingFolders: string;
            /**
             * Format: int32
             * @description How many entries of a client's history are read.
             * @default 60
             */
            downloadClientHistoryLimit: number;
        };
        /**
         * @description Where a download is, as its client tells it.
         * @enum {string}
         */
        DownloadItemStatus: "queued" | "paused" | "downloading" | "completed" | "failed" | "warning";
        /**
         * @description How a release is downloaded.
         * @enum {string}
         */
        DownloadProtocol: "torrent" | "usenet";
        /** @description One episode of a series. */
        Episode: {
            ids: components["schemas"]["BTreeMap"];
            /**
             * Format: int32
             * @description 0 for a special.
             */
            season: number;
            /** Format: int32 */
            number: number;
            /**
             * Format: int32
             * @description Position in the series counted without seasons, as anime is numbered.
             */
            absoluteNumber: number | null;
            /**
             * Format: int32
             * @description For a special: the season it is shown after.
             */
            airsAfterSeason: number | null;
            /**
             * Format: int32
             * @description For a special: the season it is shown within, before the episode below.
             */
            airsBeforeSeason: number | null;
            /** Format: int32 */
            airsBeforeEpisode: number | null;
            title: string | null;
            overview: string | null;
            /** Format: date */
            airDate: string | null;
            /** Format: date-time */
            airDateUtc: string | null;
            /**
             * Format: int32
             * @description Length in minutes.
             */
            runtime: number | null;
            /** @description `season`, `midseason` or `series` when the episode is a finale. */
            finale: string | null;
            ratings: components["schemas"]["Rating"][];
            images: components["schemas"]["Image"][];
        };
        /** @description Error body returned by every API endpoint. */
        ErrorBody: {
            /**
             * @description Stable identifier of the kind of error: `not_found`, `invalid`, `conflict`,
             *     `safe_mode`, `refused`, `unavailable` or `internal`.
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
        /** @description An option of a select field. */
        FieldOption: {
            value: string;
            name: string;
        };
        FieldProblem: {
            field: string;
            message: string;
        };
        /** @description One setting of an indexer, by name. */
        FieldValue: {
            name: string;
            value: unknown;
        };
        /**
         * @description Which date imported files are given.
         * @enum {string}
         */
        FileDate: "none" | "localAirDate" | "release";
        /** @description One condition of a filter. */
        FilterCondition: {
            /** @description What is compared: a field of the list, such as `monitored` or `data.studio`. */
            key: string;
            /**
             * @description The comparison: `equal`, `notEqual`, `lessThan`, `lessThanOrEqual`, `greaterThan`,
             *     `greaterThanOrEqual`, `contains`, `notContains`, `inLast`, `notInLast`, `inNext`,
             *     `notInNext`.
             */
            type: string;
            /** @description What it is compared with: one value or several. */
            value: unknown;
        };
        /** @description The score a profile gives a custom format. */
        FormatScore: {
            /** Format: int64 */
            format: number;
            /** @description The format's name, filled in when the profile is read. */
            name?: string;
            /** Format: int32 */
            score: number;
        };
        FormatScoreInput: {
            /** Format: int64 */
            format: number;
            /** Format: int32 */
            score: number;
        };
        /** @description How current an answer is and where it came from. */
        Freshness: {
            /** @description At least one part of the answer is older than it should be, because its provider could not be asked. */
            stale: boolean;
            /**
             * Format: date-time
             * @description Since when the oldest such part has been out of date.
             */
            staleSince: string | null;
            /**
             * Format: date-time
             * @description When the oldest part of the answer was fetched from its provider.
             */
            fetchedAt: string | null;
            /** @description Every provider that was considered, in the order of the settings. */
            sources: components["schemas"]["SourceReport"][];
        };
        /** @description A release, as an indexer described it, that is to be downloaded. */
        GrabRelease: {
            title: string;
            protocol: components["schemas"]["DownloadProtocol"];
            /** @description Where the NZB or torrent file is, or a magnet link. */
            downloadUrl: string;
            /** @description The indexer's id for the release. */
            guid?: string | null;
            /** @description A magnet link the indexer gave besides the download address. */
            magnetUrl?: string | null;
            /** @description The info hash of a torrent, when the indexer said it. */
            infoHash?: string | null;
            /** @description Name of the indexer it came from. */
            indexer?: string | null;
            /** Format: int64 */
            indexerId?: number | null;
            /**
             * Format: int64
             * @description The download client the indexer is set to send its releases to.
             */
            downloadClientId?: number | null;
            /**
             * Format: int64
             * @description Bytes.
             */
            size?: number | null;
            /** Format: date-time */
            publishedAt?: string | null;
            /** @description How long the indexer wants it seeded. */
            seed?: components["schemas"]["SeedGoals"];
            /** @description Headers the indexer needs on the request for the file, such as its key. */
            downloadHeaders?: {
                [key: string]: string;
            };
            /** @description The name of the release's quality, as the decision engine saw it. */
            quality?: string | null;
            languages?: string[];
            /** @description Flags the indexer set: freeleech, internal, scene and the like. */
            indexerFlags?: string[];
            source?: components["schemas"]["ReleaseSource"];
        };
        /** @description What is asked for when a release is grabbed. */
        GrabRequest: {
            release: components["schemas"]["GrabRelease"];
            target?: components["schemas"]["GrabTarget"];
            /**
             * Format: int64
             * @description Use this download client instead of choosing one.
             */
            downloadClientId?: number | null;
        };
        /** @description What became of a grab. */
        GrabResult: {
            /**
             * Format: int64
             * @description The grab's id in Mediarr.
             */
            id: number;
            /** Format: int64 */
            downloadClientId: number;
            downloadClient: string;
            /** @description The client's id for the download. */
            downloadId: string;
        };
        /** @description What a grabbed release is for. */
        GrabTarget: {
            /** @description The media type of the title; none for a release that is not for the library. */
            mediaType?: string | null;
            /** Format: int64 */
            titleId?: number | null;
            /**
             * Format: int64
             * @description The tracked version the release is for.
             */
            versionId?: number | null;
            /** @description The items of the title it holds: episodes, tracks. */
            itemIds?: number[];
            /** @description The title's tags: a client with tags only takes releases for titles with one of them. */
            tags?: number[];
            /**
             * @description The release is of something that came out within the last 14 days; clients give
             *     those their recent priority.
             */
            recent?: boolean;
        };
        HealthIssue: {
            /** @description Name of the check that reported it. */
            source: string;
            level: components["schemas"]["Level"];
            message: string;
        };
        /**
         * @description What a history record tells of.
         * @enum {string}
         */
        HistoryEventType: "unknown" | "grabbed" | "downloadFolderImported" | "downloadFailed" | "fileDeleted" | "folderImported" | "fileRenamed" | "downloadIgnored";
        /** @description A page of the history. */
        HistoryPage: {
            /** Format: int64 */
            page: number;
            /** Format: int64 */
            pageSize: number;
            /** Format: int64 */
            totalRecords: number;
            records: components["schemas"]["HistoryRecord"][];
        };
        /** @description An entry of the history. */
        HistoryRecord: {
            /** Format: int64 */
            id: number;
            /** Format: int64 */
            indexerId: number;
            /** Format: date-time */
            date: string;
            /** @description `query`, `rss`, `grab` or `auth`. */
            eventType: string;
            successful: boolean;
            source: string;
            query?: string | null;
            queryType?: string | null;
            categories?: string | null;
            /** Format: int32 */
            results?: number | null;
            /** Format: int64 */
            elapsedMs?: number | null;
            title?: string | null;
            message?: string | null;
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
        /** @description One result of a search or of a lookup by identifier. */
        Hit: {
            /** @description The provider that gave the result. */
            source: string;
            ids: components["schemas"]["BTreeMap"];
            title: string;
            originalTitle: string | null;
            /** Format: int32 */
            year: number | null;
            /** @description First showing, first release or founding, as far as it is known. */
            date: string | null;
            overview: string | null;
            /** @description What kind of thing this is in the provider's words, for example `Group` or `Album`. */
            kind: string | null;
            disambiguation: string | null;
            /** @description For an album: the artists it is credited to, written out. */
            artist: string | null;
            country: string | null;
            status: string | null;
            /**
             * Format: double
             * @description How well the result fits the search, when the provider says; higher is better.
             */
            score: number | null;
            images: components["schemas"]["Image"][];
        };
        /** @description Results of a search or lookup, with where they came from. */
        Hits: {
            results: components["schemas"]["Hit"][];
            freshness: components["schemas"]["Freshness"];
        };
        Ids: {
            ids: number[];
        };
        /** @description A picture of a title, a person or an item, as a provider lists it. */
        Image: {
            kind: components["schemas"]["ImageKind"];
            /** @description Where the provider serves the picture. */
            url: string;
            /** @description Where this application serves its own copy, relative to the root of the API. */
            local: string;
            /** @description The provider that listed the picture. */
            source: string;
            language: string | null;
            /**
             * Format: int32
             * @description The season the picture belongs to, when it is the picture of one season.
             */
            season: number | null;
            /** Format: int32 */
            width: number | null;
            /** Format: int32 */
            height: number | null;
            /**
             * Format: double
             * @description How the provider ranks the picture among its like; higher is better.
             */
            score: number | null;
        };
        /**
         * @description What a picture shows.
         * @enum {string}
         */
        ImageKind: "poster" | "fanart" | "banner" | "logo" | "clearart" | "thumb" | "disc" | "headshot" | "screenshot" | "cover" | "other";
        /** @description One file to import. */
        ImportFile: {
            path: string;
            /** @description The name of the release's folder the file came in. */
            folderName?: string | null;
            /** Format: int64 */
            titleId: number;
            /**
             * Format: int64
             * @description The version it goes to; the title's first when left out.
             */
            versionId?: number | null;
            /** @description The items it holds; read from its name when left out. */
            itemIds?: number[] | null;
            quality?: components["schemas"]["StoredQuality"] | null;
            /** @description Language names to record instead of those read from its name. */
            languages?: string[] | null;
            releaseGroup?: string | null;
            edition?: string | null;
            /** @description The download it came from, to tie it to the grab. */
            downloadId?: string | null;
        };
        /** @description What became of one file. */
        ImportFileResult: {
            path: string;
            imported: boolean;
            destination: string | null;
            /** Format: int64 */
            fileId: number | null;
            rejections: components["schemas"]["ImportRejection"][];
            errors: string[];
        };
        /** @description An action of a list's form, with the settings as they stand in it. */
        ImportListActionRequest: {
            /** @description The kind of list. */
            implementation: string;
            mediaType: string;
            /**
             * Format: int64
             * @description The saved list the form edits, when it edits one.
             */
            id?: number | null;
            settings?: unknown;
            /** @description What else the action takes (for example the code of a sign-in). */
            query?: unknown;
        };
        /** @description What an action of a list answers. */
        ImportListActionResult: {
            /** @description What to show or use: a code to enter, an address to visit, the choices of a field. */
            data: unknown;
            /**
             * @description Settings to put into the form (what a sign-in gave); secrets are in the clear, as the
             *     person who signed in is the one who gets them.
             */
            settings: {
                [key: string]: unknown;
            };
            /** @description The person has not finished yet: ask again after a few seconds. */
            pending: boolean;
        };
        /**
         * @description How a bulk change treats the tags it names.
         * @enum {string}
         */
        ImportListApplyTags: "add" | "remove" | "replace";
        /** @description A change made to several lists at once; what is left out stays as it is. */
        ImportListBulkChange: {
            ids: number[];
            enabled?: boolean | null;
            enableAuto?: boolean | null;
            monitor?: string | null;
            searchOnAdd?: boolean | null;
            /** Format: int64 */
            rootFolderId?: number | null;
            /** Format: int64 */
            profileId?: number | null;
            /** @description Settings of the first version, put over those the lists have. */
            versionData?: {
                [key: string]: unknown;
            } | null;
            tags?: number[] | null;
            applyTags?: components["schemas"]["ImportListApplyTags"];
        };
        /** @description An exclusion as it is added or changed. */
        ImportListExclusionInput: {
            mediaType: string;
            /** @description At least one identifier, by provider. */
            links: {
                [key: string]: string;
            };
            title: string;
            /** Format: int32 */
            year?: number | null;
        };
        /** @description An exclusion, as the API gives it out. */
        ImportListExclusionResource: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            /** @description The title's identifiers at metadata providers, by provider (`tmdb`, `imdb`, `tvdb`). */
            links: {
                [key: string]: string;
            };
            title: string;
            /** Format: int32 */
            year: number | null;
            /** Format: date-time */
            createdAt: string;
        };
        /** @description How many exclusions were removed. */
        ImportListExclusionsRemoved: {
            /** Format: int64 */
            removed: number;
        };
        /** @description How a list has been doing. */
        ImportListHealth: {
            /**
             * Format: date-time
             * @description When it was last read in full.
             */
            lastSync: string | null;
            /**
             * Format: date-time
             * @description When it started failing, when it is failing.
             */
            failingSince: string | null;
            /** Format: date-time */
            lastFailure: string | null;
            /**
             * Format: date-time
             * @description Until when it is left alone.
             */
            disabledTill: string | null;
            lastError: string | null;
        };
        /** @description Ids of import lists. */
        ImportListIds: {
            ids: number[];
        };
        /** @description An import list as it is added or changed. */
        ImportListInput: {
            name: string;
            /** @description The kind's id, for example `TraktListImport`. Cannot be changed later. */
            implementation: string;
            /** @description The media type the list adds titles of. Cannot be changed later. */
            mediaType: string;
            enabled?: boolean;
            enableAuto?: boolean;
            /** @description What is monitored of a title that is added; the media type's first choice when left out. */
            monitor?: string | null;
            searchOnAdd?: boolean;
            /**
             * Format: int64
             * @description Where added titles go. Needed for a list that adds automatically.
             */
            rootFolderId?: number | null;
            /**
             * Format: int64
             * @description The quality profile of added titles; the media type's first when left out.
             */
            profileId?: number | null;
            versionData?: unknown;
            /**
             * @description Settings by field key; left-out fields get their default, and a secret sent as
             *     `********` keeps the stored one.
             */
            settings?: unknown;
            tags?: number[];
        };
        /** @description A kind of import list, as the interface offers it. */
        ImportListKindResource: {
            /** @description Stored with every list of this kind. */
            id: string;
            name: string;
            description: string;
            /** @description The service's own site. */
            infoUrl: string;
            listType: components["schemas"]["ListType"];
            /**
             * Format: int64
             * @description The least time between two readings, in seconds.
             */
            minRefreshInterval: number;
            /** @description The media types it can add titles of. */
            mediaTypes: string[];
            fields: components["schemas"]["ListField"][];
        };
        /**
         * @description What a list is made of, which decides the media types it can add to. Each media type that
         *     takes lists declares one ([`ImportListUse`]); a list kind says which kinds it serves.
         * @enum {string}
         */
        ImportListMediaKind: "movie" | "series";
        /** @description A media type that takes import lists, with what its lists can monitor. */
        ImportListMediaType: {
            id: string;
            label: string;
            kind: components["schemas"]["ImportListMediaKind"];
            monitorOptions: components["schemas"]["ImportListMonitorOption"][];
        };
        /** @description One thing that can be monitored of a title a list adds. */
        ImportListMonitorOption: {
            value: string;
            label: string;
        };
        /** @description An import list, as the API gives it out: secrets masked. */
        ImportListResource: {
            /** Format: int64 */
            id: number;
            name: string;
            /** @description The media type the list adds titles of. */
            mediaType: string;
            /** @description The kind's id. */
            implementation: string;
            /** @description The kind's name. */
            implementationName: string;
            listType: components["schemas"]["ListType"];
            enabled: boolean;
            /** @description Add what the list returns without being asked. */
            enableAuto: boolean;
            /** @description What is monitored of a title that is added. */
            monitor: string;
            searchOnAdd: boolean;
            /** Format: int64 */
            rootFolderId: number | null;
            /** Format: int64 */
            profileId: number | null;
            /**
             * @description Settings of the first version of a title that is added (for movies the minimum
             *     availability).
             */
            versionData: unknown;
            /** Format: int32 */
            listOrder: number;
            /**
             * Format: int64
             * @description The least time between two readings of the list, in seconds.
             */
            minRefreshInterval: number;
            /** @description The settings, with every secret that is set shown as `********`. */
            settings: unknown;
            tags: number[];
            health: components["schemas"]["ImportListHealth"];
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
        };
        /** @description What the interface needs to offer lists: the kinds and the media types that take them. */
        ImportListSchema: {
            kinds: components["schemas"]["ImportListKindResource"][];
            mediaTypes: components["schemas"]["ImportListMediaType"][];
        };
        ImportListSettings: {
            /**
             * @description What happens to titles that are in the library but on no list. Only acted on when
             *     every list could be read.
             * @default disabled
             */
            listSyncLevel: components["schemas"]["CleanLibraryLevel"];
        };
        /** @description Which list to read. */
        ImportListSyncRequest: {
            /**
             * Format: int64
             * @description Only this list, and at once; all lists that are due when left out.
             */
            listId?: number | null;
        };
        /** @description One thing a test of a list found wrong. */
        ImportListTestFailure: {
            /** @description The setting it is about, when it is about one. */
            field: string | null;
            message: string;
            /** @description It works, but not as well as it could. */
            warning: boolean;
        };
        /** @description The result of testing a list. */
        ImportListTestResult: {
            /**
             * Format: int64
             * @description Id of the saved list, when a saved list was tested.
             */
            id: number | null;
            name: string | null;
            /** @description Nothing but warnings, if anything, was found. */
            ok: boolean;
            failures: components["schemas"]["ImportListTestFailure"][];
            /**
             * Format: int64
             * @description How many titles the list gave.
             */
            count: number;
        };
        /** @description A title that lists returned, with what is known of it here. */
        ImportListTitleResource: {
            mediaType: string;
            links: {
                [key: string]: string;
            };
            title: string;
            /** Format: int32 */
            year: number | null;
            /** @description The lists that returned it. */
            lists: number[];
            /** @description It is in the library already. */
            isExisting: boolean;
            /** Format: int64 */
            titleId: number | null;
            /** @description It is on the exclusions. */
            isExcluded: boolean;
        };
        /**
         * @description How a file gets into the library.
         * @enum {string}
         */
        ImportMode: "auto" | "move" | "copy";
        /** @description A rejection of a file, with whether trying again later could change it. */
        ImportRejection: {
            /** @description Upstream's `ImportRejectionReason`. */
            reason: string;
            message: string;
            /** @description `permanent` or `temporary`. */
            kind: string;
        };
        /**
         * @description A mark an indexer puts on a release.
         * @enum {string}
         */
        IndexerFlag: "internal" | "exclusive" | "freeleech" | "neutralleech" | "halfleech" | "scene" | "doubleupload";
        /** @description What is sent to add or change an indexer. */
        IndexerInput: {
            name: string;
            implementation: string;
            definition?: string | null;
            enable?: boolean;
            redirect?: boolean;
            /** Format: int32 */
            priority?: number;
            /** Format: int64 */
            appProfileId?: number | null;
            fields?: components["schemas"]["FieldValue"][];
            tags?: number[];
        };
        /** @description How a search went on one indexer. */
        IndexerOutcome: {
            /** Format: int64 */
            indexerId: number;
            indexer: string;
            releases: number;
            /** Format: int64 */
            elapsedMs: number;
            error?: string | null;
            /** @description Why the indexer was not asked at all. */
            skipped?: string | null;
        };
        /** @description A release found on an indexer. */
        IndexerRelease: {
            guid?: string | null;
            title?: string | null;
            description?: string | null;
            /** Format: int64 */
            size?: number | null;
            downloadUrl?: string | null;
            magnetUrl?: string | null;
            infoHash?: string | null;
            infoUrl?: string | null;
            commentUrl?: string | null;
            posterUrl?: string | null;
            /** Format: date-time */
            publishDate?: string | null;
            /** Format: int32 */
            grabs?: number | null;
            /** Format: int32 */
            files?: number | null;
            /** Format: int32 */
            seeders?: number | null;
            /** Format: int32 */
            peers?: number | null;
            /** Format: double */
            minimumRatio?: number | null;
            /** Format: int64 */
            minimumSeedTime?: number | null;
            /** Format: double */
            downloadVolumeFactor?: number | null;
            /** Format: double */
            uploadVolumeFactor?: number | null;
            /** Format: int64 */
            imdbId: number;
            /** Format: int64 */
            tmdbId: number;
            /** Format: int64 */
            tvdbId: number;
            /** Format: int64 */
            tvRageId: number;
            /** Format: int64 */
            tvMazeId: number;
            /** Format: int64 */
            traktId: number;
            /** Format: int64 */
            doubanId: number;
            /** Format: int32 */
            year: number;
            author?: string | null;
            bookTitle?: string | null;
            publisher?: string | null;
            artist?: string | null;
            album?: string | null;
            label?: string | null;
            track?: string | null;
            genres: string[];
            languages: string[];
            subs: string[];
            categories: components["schemas"]["Category"][];
            indexerFlags: components["schemas"]["IndexerFlag"][];
            scene?: boolean | null;
        };
        /** @description An indexer a user added. */
        IndexerResource: {
            /** Format: int64 */
            id: number;
            name: string;
            implementation: string;
            definition?: string | null;
            enable: boolean;
            redirect: boolean;
            /** Format: int32 */
            priority: number;
            /** Format: int64 */
            appProfileId: number;
            protocol: components["schemas"]["Protocol"];
            privacy: components["schemas"]["Privacy"];
            language: string;
            description: string;
            siteLink: string;
            links: string[];
            supportsRss: boolean;
            supportsSearch: boolean;
            supportsRedirect: boolean;
            supportsPagination: boolean;
            capabilities: components["schemas"]["CapabilitiesResource"];
            fields: components["schemas"]["SchemaField"][];
            tags: number[];
            /** Format: date-time */
            added: string;
            status?: components["schemas"]["IndexerStatus"] | null;
            /** @description Set when the definition the indexer was added from is no longer available. */
            definitionMissing: boolean;
        };
        /** @description An indexer that can be added: a definition, or a Newznab or Torznab preset. */
        IndexerSchema: {
            implementation: string;
            definition?: string | null;
            name: string;
            description: string;
            language: string;
            protocol: components["schemas"]["Protocol"];
            privacy: components["schemas"]["Privacy"];
            links: string[];
            supportsRss: boolean;
            supportsSearch: boolean;
            supportsRedirect: boolean;
            supportsPagination: boolean;
            capabilities: components["schemas"]["CapabilitiesResource"];
            fields: components["schemas"]["SchemaField"][];
            /** @description Where the definition comes from: `bundled`, `custom`, or `preset`. */
            source: string;
        };
        /** @description Settings of the indexer service. */
        IndexerSettings: {
            /**
             * Format: int32
             * @description How long a search waits for an indexer, in seconds.
             * @default 100
             */
            searchTimeoutSecs: number;
            /**
             * Format: int32
             * @description How long the history of searches and grabs is kept, in days; 0 keeps it for ever.
             * @default 30
             */
            historyRetentionDays: number;
        };
        /** @description What one indexer did in a period. */
        IndexerStats: {
            /** Format: int64 */
            indexerId: number;
            indexerName: string;
            /** Format: int64 */
            averageResponseTime: number;
            /** Format: int64 */
            averageGrabResponseTime: number;
            /** Format: int64 */
            numberOfQueries: number;
            /** Format: int64 */
            numberOfGrabs: number;
            /** Format: int64 */
            numberOfRssQueries: number;
            /** Format: int64 */
            numberOfAuthQueries: number;
            /** Format: int64 */
            numberOfFailedQueries: number;
            /** Format: int64 */
            numberOfFailedGrabs: number;
            /** Format: int64 */
            numberOfFailedRssQueries: number;
            /** Format: int64 */
            numberOfFailedAuthQueries: number;
        };
        /** @description How an indexer has been doing. */
        IndexerStatus: {
            /** Format: int64 */
            indexerId: number;
            /** Format: date-time */
            initialFailure?: string | null;
            /** Format: date-time */
            mostRecentFailure?: string | null;
            /** Format: int32 */
            escalationLevel: number;
            /** Format: date-time */
            disabledTill?: string | null;
            message?: string | null;
        };
        /** @description The outcome of a test. */
        IndexerTestResult: {
            ok: boolean;
            message: string;
            problems?: components["schemas"]["FieldProblem"][];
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
        /**
         * @description The kind of thing metadata is about. A provider serves one or more kinds; a media type
         *     needs exactly one.
         * @enum {string}
         */
        Kind: "movie" | "series" | "music";
        /** @description The label that put a release out. */
        Label: {
            name: string;
            catalogNumber: string | null;
            ids: components["schemas"]["BTreeMap"];
        };
        LanguageField: {
            /** Format: int32 */
            value: number;
            exceptLanguage?: boolean;
        };
        /** @enum {string} */
        Level: "notice" | "warning" | "error";
        /** @description The rate limit kept for a provider. */
        LimitStatus: {
            /** Format: int32 */
            requests: number;
            /** Format: int64 */
            perSeconds: number;
            /** @description Whether the provider publishes the limit or it was chosen here. */
            source: string;
        };
        /** @description A page about an artist or an album somewhere else. */
        Link: {
            /** @description What the page is, as the provider names it, for example `discogs`. */
            kind: string;
            url: string;
        };
        /** @description One setting of an import list, as the interface should offer it. */
        ListField: {
            /** @description Name of the property in the settings object. */
            key: string;
            label: string;
            /** @description A sentence or two for whoever fills it in. */
            help: string;
            /** @description What kind of value a field takes. */
            kind: {
                /** @enum {string} */
                type: "text";
            } | {
                /** @enum {string} */
                type: "password";
            } | {
                /** Format: int64 */
                min: number;
                /** Format: int64 */
                max: number;
                /** @enum {string} */
                type: "number";
            } | {
                /** @enum {string} */
                type: "checkbox";
            } | {
                options: components["schemas"]["ListFieldOption"][];
                /** @enum {string} */
                type: "select";
            } | {
                options: components["schemas"]["ListFieldOption"][];
                action: string | null;
                /** @enum {string} */
                type: "multiSelect";
            } | {
                /** @enum {string} */
                type: "signIn";
            };
            /** @description The value until it is changed. */
            default: unknown;
            /** @description Shown only to those who ask for every setting. */
            advanced: boolean;
            /** @description Kept by the list itself (a token the sign-in gives): never shown as a field. */
            hidden: boolean;
            /** @description Must not be left empty. */
            required: boolean;
            /** @description Shown in the empty control as an example. */
            placeholder: string | null;
        };
        /** @description One choice of a field that takes one of a fixed set of values. */
        ListFieldOption: {
            value: string;
            label: string;
        };
        /**
         * @description How the interface groups kinds of list (upstream `ImportListType`).
         * @enum {string}
         */
        ListType: "program" | "tmdb" | "trakt" | "plex" | "simkl" | "other" | "advanced";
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
        /** @description What a manual import would make of a file. */
        ManualImportCandidate: {
            path: string;
            /** @description Below the folder that was looked through. */
            relativePath: string;
            folderName: string | null;
            name: string;
            /** Format: int64 */
            size: number;
            mediaType: string | null;
            /** Format: int64 */
            titleId: number | null;
            titleName: string | null;
            /** Format: int64 */
            versionId: number | null;
            itemIds: number[];
            quality: components["schemas"]["StoredQuality"];
            qualityName: string;
            languages: string[];
            releaseGroup: string | null;
            edition: string | null;
            customFormats: string[];
            /** Format: int32 */
            customFormatScore: number;
            downloadId: string | null;
            rejections: components["schemas"]["ImportRejection"][];
        };
        /** @description A manual import to carry out. */
        ManualImportRequest: {
            files: components["schemas"]["ImportFile"][];
            importMode?: components["schemas"]["ImportMode"];
        };
        /** @description How the release scene and AniDB number a series. */
        MappingsAnswer: {
            /** @description Episodes whose scene numbering differs from the provider's (TheXEM). */
            sceneNumbers: components["schemas"]["SceneNumber"][];
            /** @description The names the scene gives the series, by season (TheXEM). */
            sceneNames: components["schemas"]["SceneName"][];
            /** @description The AniDB entries of the series with their numbering (Anime-Lists). */
            anime: components["schemas"]["AnimeEntry"][];
            freshness: components["schemas"]["Freshness"];
        };
        /** @description A media file of one version of a title. */
        MediaFile: {
            /** Format: int64 */
            id: number;
            /** Format: int64 */
            titleId: number;
            /** Format: int64 */
            versionId: number;
            /** @description The items of the title the file holds; empty when it holds the whole title. */
            itemIds: number[];
            /** @description The path below the version's folder. */
            relativePath: string;
            /** @description The whole path, in the version's folder. */
            path: string;
            /**
             * Format: int64
             * @description Bytes.
             */
            size: number;
            /** @description The quality as the release pipeline describes it. */
            quality: unknown;
            qualityName: string;
            languages: string[];
            /** @description Ids of the custom formats the file matches. */
            customFormats: number[];
            /** Format: int32 */
            customFormatScore: number;
            mediaInfo: components["schemas"]["MediaInfo"] | null;
            releaseGroup: string | null;
            edition: string | null;
            /** @description The name of the release the file came from. */
            sceneName: string | null;
            /** @description Where the file was before it was imported. */
            originalPath: string | null;
            indexerFlags: string[];
            /** Format: date-time */
            addedAt: string;
            /** Format: date-time */
            updatedAt: string;
        };
        /** @description One record of the history. */
        MediaHistoryRecord: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            /** Format: int64 */
            titleId: number | null;
            /** Format: int64 */
            versionId: number | null;
            itemIds: number[];
            eventType: components["schemas"]["HistoryEventType"];
            /** @description The release or file the record is about. */
            sourceTitle: string;
            /** @description The quality as the release pipeline describes it. */
            quality: unknown;
            qualityName: string | null;
            languages: string[];
            /** @description Names of the custom formats it matched. */
            customFormats: string[];
            /** Format: int32 */
            customFormatScore: number;
            /** @description The download client's id for the download. */
            downloadId: string | null;
            /** @description Whatever else is known: the indexer, the client, paths, the reason for a failure. */
            data: {
                [key: string]: string;
            };
            /** Format: date-time */
            date: string;
        };
        /** @description What is in a media file. */
        MediaInfo: {
            /**
             * Format: int32
             * @default 0
             */
            schemaRevision: number;
            /**
             * @description `matroska,webm`, `mov,mp4,m4a,3gp,3g2,mj2`...
             * @default null
             */
            container: string | null;
            /**
             * @description The codec as ffprobe names it: `h264`, `hevc`, `av1`.
             * @default null
             */
            videoFormat: string | null;
            /**
             * @description As names show it: `x264`, `x265`, `AV1`.
             * @default null
             */
            videoCodec: string | null;
            /** @default null */
            videoCodecId: string | null;
            /** @default null */
            videoProfile: string | null;
            /**
             * Format: int64
             * @default null
             */
            videoBitrate: number | null;
            /**
             * Format: int32
             * @default null
             */
            videoBitDepth: number | null;
            /**
             * Format: int32
             * @default 0
             */
            videoMultiViewCount: number;
            /** @default null */
            videoColorPrimaries: string | null;
            /** @default null */
            videoTransferCharacteristics: string | null;
            /**
             * @description `HDR` or none.
             * @default null
             */
            videoDynamicRange: string | null;
            /**
             * @description `DV`, `HDR10`, `HDR10Plus`, `HLG`, `DV HDR10`...
             * @default null
             */
            videoDynamicRangeType: string | null;
            /**
             * Format: int32
             * @default null
             */
            width: number | null;
            /**
             * Format: int32
             * @default null
             */
            height: number | null;
            /**
             * Format: double
             * @default null
             */
            videoFps: number | null;
            /**
             * @description `Progressive`, `Interlaced`.
             * @default null
             */
            scanType: string | null;
            /** @default null */
            audioFormat: string | null;
            /**
             * @description As names show it: `DTS-HD MA`, `TrueHD Atmos`, `EAC3`.
             * @default null
             */
            audioCodec: string | null;
            /** @default null */
            audioProfile: string | null;
            /**
             * Format: int64
             * @default null
             */
            audioBitrate: number | null;
            /**
             * Format: double
             * @default null
             */
            audioChannels: number | null;
            /**
             * Format: int32
             * @default 0
             */
            audioStreamCount: number;
            /**
             * Format: int32
             * @default null
             */
            audioSampleRate: number | null;
            /**
             * Format: int32
             * @default null
             */
            audioBitsPerSample: number | null;
            /**
             * @description ISO 639-2 codes, one per audio stream.
             * @default []
             */
            audioLanguages: string[];
            /**
             * @description ISO 639-2 codes, one per subtitle stream.
             * @default []
             */
            subtitles: string[];
            /**
             * Format: double
             * @description Seconds.
             * @default null
             */
            runTime: number | null;
            /** @default null */
            title: string | null;
        };
        /** @description The media management settings. */
        MediaManagementSettings: {
            /**
             * @description Deleted files go here instead of being removed; empty removes them.
             * @default
             */
            recycleBin: string;
            /**
             * Format: int32
             * @description Files in the recycle bin older than this many days are removed; 0 keeps them.
             * @default 7
             */
            recycleBinCleanupDays: number;
            /**
             * @description Make a folder for every title when it is added, even before it has files.
             * @default false
             */
            createEmptyFolders: boolean;
            /**
             * @description Remove a title's folder when the last file in it was deleted or moved away.
             * @default false
             */
            deleteEmptyFolders: boolean;
            /** @default none */
            fileDate: components["schemas"]["FileDate"];
            /** @default always */
            rescanAfterRefresh: components["schemas"]["RescanAfterRefresh"];
            /**
             * @description Rename a title's folder when its name format gives another name.
             * @default false
             */
            autoRenameFolders: boolean;
            /**
             * @description Change the permissions of imported files and folders (Linux and macOS).
             * @default false
             */
            setPermissionsLinux: boolean;
            /**
             * @description Octal mode given to folders; files get the same without the execute bits.
             * @default 755
             */
            chmodFolder: string;
            /**
             * @description Group (name or id) given to imported files and folders; empty leaves it.
             * @default
             */
            chownGroup: string;
            /**
             * @description Import the files that came with a download besides the media files.
             * @default false
             */
            importExtraFiles: boolean;
            /**
             * @description Extensions of the extra files to import, separated by commas: `srt,nfo`.
             * @default srt
             */
            extraFileExtensions: string;
            /**
             * @description Read what is inside media files (codecs, resolution, languages) with ffprobe.
             * @default true
             */
            enableMediaInfo: boolean;
            /**
             * @description Where ffprobe is (the program or its folder); empty looks for it on the PATH.
             * @default
             */
            ffprobePath: string;
            /**
             * @description Import with a script instead of moving, copying or linking.
             * @default false
             */
            useScriptImport: boolean;
            /** @default  */
            scriptImportPath: string;
            /**
             * @description Unmonitor a title or item when its file is deleted from disk outside Mediarr.
             * @default false
             */
            autoUnmonitorPreviouslyDownloaded: boolean;
            /**
             * @description Import without looking at the free space of the destination first.
             * @default false
             */
            skipFreeSpaceCheckWhenImporting: boolean;
            /**
             * Format: int32
             * @description Megabytes that must stay free on the disk of a root folder after an import.
             * @default 100
             */
            minimumFreeSpaceWhenImporting: number;
            /**
             * @description Copy files with hard links when the download is on the same disk.
             * @default true
             */
            copyUsingHardlinks: boolean;
        };
        /**
         * @description What a release holds: a film, episodes of a series, or music.
         * @enum {string}
         */
        MediaReleaseKind: "movie" | "episode" | "music";
        /** @description A media type that has metadata, and the providers it can take it from. */
        MediaSources: {
            /** @description The identifier of the media type. */
            id: string;
            /** @description What its titles are called: `Movies`. */
            plural: string;
            /** @description The kind of metadata it takes. */
            kind: components["schemas"]["Kind"];
            /** @description The order the media type declared, used until the user sets one. */
            declared: components["schemas"]["SourceOrder"];
            /** @description Every provider each list may hold, in no particular order. */
            choices: components["schemas"]["SourceOrder"];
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
            /** @description The dates the calendar shows for titles of this type. */
            calendar?: components["schemas"]["CalendarDate"][];
        };
        /** @description One disc, record or other medium of a release. */
        Medium: {
            /** Format: int32 */
            position: number;
            title: string | null;
            format: string | null;
            /** Format: int32 */
            trackCount: number;
            tracks: components["schemas"]["Track"][];
        };
        /** @description A metadata writer as the API gives it. */
        MetadataConsumer: {
            /** Format: int64 */
            id: number;
            /** @description Which writer it is: `XbmcMetadata`, `MediaBrowserMetadata`, `RoksboxMetadata` or `WdtvMetadata`. */
            implementation: string;
            name: string;
            /** @description A word of warning about the writer. */
            message: string | null;
            enabled: boolean;
            /** @description The settings, every one of the writer's fields. */
            settings: unknown;
            fields: components["schemas"]["MetadataConsumerField"][];
            /** @description The kinds of media it writes files for. */
            kinds: components["schemas"]["MetadataFilesKind"][];
        };
        /** @description One setting of a metadata writer, as the interface should offer it. */
        MetadataConsumerField: {
            /** @description Name of the property in the settings object. */
            key: string;
            label: string;
            /** @description A sentence for whoever fills it in. */
            help: string;
            /** @description What kind of value a field takes. */
            kind: {
                /** @enum {string} */
                type: "checkbox";
            } | {
                options: components["schemas"]["MetadataFieldOption"][];
                /** @enum {string} */
                type: "select";
            };
            default: unknown;
            section: components["schemas"]["MetadataFieldSection"];
            /** @description Shown only to those who ask for every setting. */
            advanced: boolean;
        };
        /** @description What of a writer can be changed. */
        MetadataConsumerInput: {
            enabled: boolean;
            /** @description Settings left out keep what is stored. */
            settings?: unknown;
        };
        /** @description What the interface needs to offer a writer: its fields and what they start as. */
        MetadataConsumerSchema: {
            implementation: string;
            name: string;
            message: string | null;
            fields: components["schemas"]["MetadataConsumerField"][];
            defaults: unknown;
            kinds: components["schemas"]["MetadataFilesKind"][];
        };
        /** @description One choice of a field that takes one of a fixed set of values. */
        MetadataFieldOption: {
            value: string;
            label: string;
        };
        /**
         * @description What a setting is about, as upstream groups them.
         * @enum {string}
         */
        MetadataFieldSection: "metadata" | "image";
        /**
         * @description What a title is, as far as the files that describe it go.
         * @enum {string}
         */
        MetadataFilesKind: "movie" | "series" | "music";
        /**
         * @description What was done to a video release besides its source (Radarr's `Modifier`).
         * @enum {string}
         */
        Modifier: "none" | "regional" | "screener" | "rawHd" | "brDisk" | "remux";
        MonitoredInput: {
            /** @description Items of the version's title. */
            itemIds: number[];
            monitored: boolean;
            /** @description Whether everything below each item follows. */
            withDescendants?: boolean;
        };
        /** @description A film with everything the providers know about it. */
        Movie: {
            /** @description Identifiers of the film at every provider that knows it, by scheme (`tmdb`, `imdb`, `tvdb`). */
            ids: components["schemas"]["BTreeMap"];
            title: string;
            originalTitle: string | null;
            /** @description ISO 639 code of the language the film was made in. */
            originalLanguage: string | null;
            overview: string | null;
            tagline: string | null;
            /** Format: int32 */
            year: number | null;
            /** @description The state of the film as the provider words it, for example `Released`. */
            status: string | null;
            /**
             * Format: int32
             * @description Length in minutes.
             */
            runtime: number | null;
            /**
             * Format: date
             * @description The earliest theatrical release.
             */
            inCinemas: string | null;
            /**
             * Format: date
             * @description The earliest digital release.
             */
            digitalRelease: string | null;
            /**
             * Format: date
             * @description The earliest release on disc.
             */
            physicalRelease: string | null;
            /** @description Every release in every country, as far as the provider lists them. */
            releaseDates: components["schemas"]["ReleaseDate"][];
            certifications: components["schemas"]["Certification"][];
            genres: string[];
            keywords: string[];
            studios: components["schemas"]["Company"][];
            ratings: components["schemas"]["Rating"][];
            /** Format: double */
            popularity: number | null;
            website: string | null;
            /** @description The identifier of a trailer on YouTube. */
            trailer: string | null;
            alternateTitles: components["schemas"]["AlternateTitle"][];
            translations: components["schemas"]["Translation"][];
            images: components["schemas"]["Image"][];
            collection: components["schemas"]["CollectionRef"] | null;
            credits: components["schemas"]["Credit"][];
            /** @description Identifiers of films the provider recommends beside this one. */
            recommendations: components["schemas"]["BTreeMap"][];
            /** @description The providers this answer was put together from, the first being the one most of it comes from. */
            sources: string[];
        };
        /** @description A collection. */
        MovieCollection: {
            /** Format: int64 */
            id: number;
            /** Format: int64 */
            tmdbId: number;
            title: string;
            sortTitle: string;
            overview: string | null;
            poster: string | null;
            fanart: string | null;
            /** @description Films of a monitored collection are added by themselves. */
            monitored: boolean;
            /** Format: int64 */
            rootFolderId: number | null;
            /** Format: int64 */
            profileId: number | null;
            minimumAvailability: string;
            searchOnAdd: boolean;
            tags: number[];
            movies: components["schemas"]["CollectionMovie"][];
            /** @description Films of the collection not in the library. */
            missing: number;
            /** Format: date-time */
            addedAt: string;
            /** Format: date-time */
            lastInfoSync: string | null;
        };
        /** @description Several collections changed at once (upstream's collection editor). */
        MovieCollectionBulkChange: components["schemas"]["MovieCollectionChange"] & {
            collectionIds: number[];
            /** @description Turn on the monitoring of the films of the collections already in the library. */
            monitorMovies?: boolean | null;
        };
        /** @description What can change of a collection. */
        MovieCollectionChange: {
            monitored?: boolean | null;
            /** Format: int64 */
            rootFolderId?: number | null;
            /** Format: int64 */
            profileId?: number | null;
            minimumAvailability?: string | null;
            searchOnAdd?: boolean | null;
            tags?: number[] | null;
        };
        /** @description Many movies changed at once (upstream's movie editor). */
        MovieEditorChange: {
            /** @default [] */
            titleIds: number[];
            /** @default null */
            monitored: boolean | null;
            /**
             * Format: int64
             * @default null
             */
            profileId: number | null;
            /** @default null */
            minimumAvailability: string | null;
            /**
             * Format: int64
             * @description Moves every version to this root folder, keeping its folder name.
             * @default null
             */
            rootFolderId: number | null;
            /**
             * @description With a new root folder: move the files along.
             * @default false
             */
            moveFiles: boolean;
            /** @default null */
            tags: number[] | null;
            /**
             * @description `add`, `remove` or `replace` (the default).
             * @default null
             */
            applyTags: string | null;
        };
        MovieEditorDelete: {
            titleIds: number[];
            deleteFiles?: boolean;
            addImportExclusion?: boolean;
        };
        /** @description A folder of a root folder that no movie of the library uses, with what TMDB thinks it is. */
        MovieImportCandidate: {
            name: string;
            path: string;
            /** @description The films that fit the folder's name, the likeliest first. */
            matches: components["schemas"]["Hit"][];
            /**
             * Format: int64
             * @description A film of the library already uses this TMDB id.
             */
            existingTitleId: number | null;
        };
        /** @description One folder to take in. */
        MovieImportExisting: {
            /** Format: int64 */
            rootFolderId: number;
            /** @description The folder's name inside the root folder. */
            folder: string;
            /** Format: int64 */
            tmdbId: number;
            /** Format: int64 */
            profileId?: number | null;
            monitored?: boolean;
            minimumAvailability?: string;
            tags?: number[];
            search?: boolean;
            /** @description `movieOnly`, `movieAndCollection` or `none`. */
            monitor?: string | null;
        };
        /**
         * @description What a colon in a name becomes when illegal characters are replaced.
         * @enum {string}
         */
        NamingColonReplacement: "delete" | "dash" | "spaceDash" | "spaceDashSpace" | "smart" | "custom";
        /**
         * @description The naming settings of one media type. Every kind has the switches; each has its own
         *     formats, and the formats of other kinds are left out.
         *
         *     - films: `standardMovieFormat`, `movieFolderFormat`;
         *     - episodes: `standardEpisodeFormat`, `dailyEpisodeFormat`, `animeEpisodeFormat`,
         *       `seriesFolderFormat`, `seasonFolderFormat`, `specialsFolderFormat`, and
         *       `multiEpisodeStyle`;
         *     - music: `standardTrackFormat`, `multiDiscTrackFormat`, `artistFolderFormat`. A `/` in a
         *       track format makes folders below the artist's folder, the album folder among them.
         */
        NamingConfig: {
            /** @description Whether files are renamed; otherwise they keep the name they came with. */
            rename: boolean;
            /** @description Whether characters that cannot be in a name are replaced (otherwise removed). */
            replaceIllegalCharacters: boolean;
            colonReplacement?: components["schemas"]["NamingColonReplacement"];
            /** @description What a colon becomes with the `custom` colon replacement. */
            customColonReplacement?: string;
            multiEpisodeStyle?: components["schemas"]["NamingMultiEpisodeStyle"];
            standardMovieFormat?: string | null;
            movieFolderFormat?: string | null;
            standardEpisodeFormat?: string | null;
            dailyEpisodeFormat?: string | null;
            animeEpisodeFormat?: string | null;
            seriesFolderFormat?: string | null;
            seasonFolderFormat?: string | null;
            specialsFolderFormat?: string | null;
            standardTrackFormat?: string | null;
            multiDiscTrackFormat?: string | null;
            artistFolderFormat?: string | null;
        };
        /**
         * @description What the formats give for the samples; a format the kind does not use, or one that cannot
         *     build a name, has none.
         */
        NamingExamples: {
            movieExample?: string | null;
            movieFolderExample?: string | null;
            singleEpisodeExample?: string | null;
            multiEpisodeExample?: string | null;
            dailyEpisodeExample?: string | null;
            animeEpisodeExample?: string | null;
            animeMultiEpisodeExample?: string | null;
            seriesFolderExample?: string | null;
            seasonFolderExample?: string | null;
            specialsFolderExample?: string | null;
            singleTrackExample?: string | null;
            multiDiscTrackExample?: string | null;
            artistFolderExample?: string | null;
        };
        /**
         * @description How a file holding several episodes is numbered (Sonarr's `MultiEpisodeStyle`), shown for
         *     episodes 1 to 3 of season 1.
         * @enum {string}
         */
        NamingMultiEpisodeStyle: "extend" | "duplicate" | "repeat" | "scene" | "range" | "prefixedRange";
        /** @description One token of the picker. */
        NamingToken: {
            /** @description The picker's section: `fileName`, `movie`, `series`, `season`, `quality`... */
            group: string;
            /** @description The token as written in a format, or a whole format for the `fileName` presets. */
            token: string;
            /** @description What it gives for upstream's sample. */
            example: string;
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
            /** @description The title's identifiers at metadata providers, by provider (`tmdb`, `imdb`, `tvdb`). */
            links?: {
                [key: string]: string;
            };
        };
        NewVersion: {
            /** @description At most 100 characters; unique within the title, without regard to case. */
            name: string;
            /** Format: int64 */
            rootFolderId: number;
            /** @description Folder name inside the root folder. Derived from the title when left out. */
            folder?: string | null;
            /**
             * Format: int64
             * @description The quality profile of the version. The media type's first profile when left out.
             */
            profileId?: number | null;
            monitored?: boolean;
            /**
             * @description The settings of this version that its media type declares (`versionFields`). Those
             *     left out get their defaults.
             */
            data?: unknown;
            /** @description Tags of this version alone, besides the tags of its title. */
            tags?: number[];
        };
        /** @description What a form action asks. */
        NotificationActionInput: {
            implementation: string;
            /**
             * Format: int64
             * @description The saved notification whose secrets masked settings stand for.
             */
            id?: number | null;
            settings?: unknown;
            /** @description Further values the action is given: what a sign in came back with. */
            query?: {
                [key: string]: string;
            };
        };
        /** @description One setting of a target, as the interface should offer it. */
        NotificationField: {
            /** @description Name of the property in the settings object. */
            key: string;
            label: string;
            /** @description A sentence or two for whoever fills it in. */
            help: string;
            /** @description What kind of value a field takes. */
            kind: {
                /** @enum {string} */
                type: "text";
            } | {
                /** @enum {string} */
                type: "url";
            } | {
                /** @enum {string} */
                type: "password";
            } | {
                /** Format: int64 */
                min: number;
                /** Format: int64 */
                max: number;
                /** @enum {string} */
                type: "number";
            } | {
                /** @enum {string} */
                type: "checkbox";
            } | {
                options: components["schemas"]["NotificationFieldOption"][];
                /** @enum {string} */
                type: "select";
            } | {
                options: components["schemas"]["NotificationFieldOption"][];
                /** @enum {string} */
                type: "multiSelect";
            } | {
                /** @enum {string} */
                type: "path";
            } | {
                /** @enum {string} */
                type: "textList";
            } | {
                /** @enum {string} */
                type: "devices";
            } | {
                /** @enum {string} */
                type: "keyValueList";
            } | {
                /** @enum {string} */
                type: "oAuth";
            };
            /** @description The value until it is changed. */
            default: unknown;
            /** @description Shown only to those who ask for every setting. */
            advanced: boolean;
            /** @description Never shown: the target keeps it itself (a token it was given). */
            hidden: boolean;
            /** @description Must not be left empty. */
            required: boolean;
            /** @description Shown in the empty control as an example. */
            placeholder: string | null;
            /** @description Where to read about the setting. */
            helpLink: string | null;
            /**
             * @description For a select that is filled by asking the target (the name of its action), or for
             *     the button of an [`FieldKind::OAuth`] field.
             */
            action: string | null;
        };
        /** @description One choice of a field that takes one of a fixed set of values. */
        NotificationFieldOption: {
            value: string;
            label: string;
        };
        /** @description A notification as it is created or changed. */
        NotificationInput: {
            /** @default false */
            onGrab: boolean;
            /** @default false */
            onDownload: boolean;
            /** @default false */
            onUpgrade: boolean;
            /** @default false */
            onRename: boolean;
            /** @default false */
            onTitleAdded: boolean;
            /** @default false */
            onTitleDelete: boolean;
            /** @default false */
            onFileDelete: boolean;
            /** @default false */
            onFileDeleteForUpgrade: boolean;
            /** @default false */
            onHealthIssue: boolean;
            /**
             * @description Whether health warnings are sent too, and not only errors.
             * @default false
             */
            includeHealthWarnings: boolean;
            /** @default false */
            onHealthRestored: boolean;
            /** @default false */
            onApplicationUpdate: boolean;
            /** @default false */
            onManualInteractionRequired: boolean;
        } & {
            name: string;
            /** @description The kind of target: one of the `id`s of the kinds. */
            implementation: string;
            /** @description The settings of the kind; a secret sent as `********` keeps its stored value. */
            settings?: unknown;
            /** @description Ids of tags: only titles with one of them are told about. */
            tags?: number[];
        };
        /** @description One kind of target and what it asks for. */
        NotificationKind: {
            id: string;
            name: string;
            link: string;
            /** @description Said above the form. */
            message?: string | null;
            /** @description The announcements the target is told about; the others are greyed in the form. */
            supports: components["schemas"]["AnnouncementKind"][];
            fields: components["schemas"]["NotificationField"][];
            /** @description The settings and triggers a new one starts with. */
            defaults: unknown;
        };
        /** @description How a notification has been doing. */
        NotificationStatus: {
            /** Format: date-time */
            failingSince?: string | null;
            /** Format: date-time */
            lastFailure?: string | null;
            /** Format: date-time */
            disabledTill?: string | null;
            lastError?: string | null;
        };
        /** @description The outcome of a test. */
        NotificationTestResult: {
            /**
             * Format: int64
             * @description The notification, when it was saved.
             */
            id?: number | null;
            name: string;
            isValid: boolean;
            error?: string | null;
        };
        NotificationView: {
            /** @default false */
            onGrab: boolean;
            /** @default false */
            onDownload: boolean;
            /** @default false */
            onUpgrade: boolean;
            /** @default false */
            onRename: boolean;
            /** @default false */
            onTitleAdded: boolean;
            /** @default false */
            onTitleDelete: boolean;
            /** @default false */
            onFileDelete: boolean;
            /** @default false */
            onFileDeleteForUpgrade: boolean;
            /** @default false */
            onHealthIssue: boolean;
            /**
             * @description Whether health warnings are sent too, and not only errors.
             * @default false
             */
            includeHealthWarnings: boolean;
            /** @default false */
            onHealthRestored: boolean;
            /** @default false */
            onApplicationUpdate: boolean;
            /** @default false */
            onManualInteractionRequired: boolean;
        } & {
            /** Format: int64 */
            id: number;
            name: string;
            implementation: string;
            implementationName: string;
            /** @description Settings with every secret shown as `********`. */
            settings: unknown;
            /** @description Whether any announcement is sent at all. */
            enabled: boolean;
            tags: number[];
            status?: components["schemas"]["NotificationStatus"] | null;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
        };
        NumberField: {
            /** Format: int32 */
            value: number;
        };
        /**
         * @description What became of asking one provider.
         * @enum {string}
         */
        Outcome: "used" | "missing" | "noKey" | "keyRejected" | "rateLimited" | "unreachable" | "noIdentifier" | "notAsked";
        /** @description One page of a longer list. */
        Page_BlocklistItem: {
            /** Format: int64 */
            page: number;
            /** Format: int64 */
            pageSize: number;
            /** Format: int64 */
            total: number;
            records: components["schemas"]["BlocklistItem"][];
        };
        /** @description One page of a longer list. */
        Page_ImportListExclusionResource: {
            /** Format: int64 */
            page: number;
            /** Format: int64 */
            pageSize: number;
            /** Format: int64 */
            total: number;
            records: components["schemas"]["ImportListExclusionResource"][];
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
        Page_MediaHistoryRecord: {
            /** Format: int64 */
            page: number;
            /** Format: int64 */
            pageSize: number;
            /** Format: int64 */
            total: number;
            records: components["schemas"]["MediaHistoryRecord"][];
        };
        /** @description One page of a longer list. */
        Page_QueueItem: {
            /** Format: int64 */
            page: number;
            /** Format: int64 */
            pageSize: number;
            /** Format: int64 */
            total: number;
            records: components["schemas"]["QueueItem"][];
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
        /** @description One page of a longer list. */
        Page_WantedEntry: {
            /** Format: int64 */
            page: number;
            /** Format: int64 */
            pageSize: number;
            /** Format: int64 */
            total: number;
            records: components["schemas"]["WantedEntry"][];
        };
        /** @description What a release title says, and the custom formats it matches. */
        ParseResult: {
            parsed: components["schemas"]["ParsedRelease"];
            /** @description The media type's custom formats the title matches, by name. */
            customFormats: components["schemas"]["CustomFormat"][];
            /**
             * Format: int32
             * @description Their score in the profile.
             */
            customFormatScore: number;
            /**
             * Format: int64
             * @description The profile that scored them.
             */
            profileId: number | null;
        };
        /** @description What a music release says about the album in it. */
        ParsedAlbum: {
            artistName: string;
            albumTitle: string;
            releaseDate?: string | null;
            /** Format: int32 */
            releaseYear?: number | null;
            discography: boolean;
            /** Format: int32 */
            discographyStart?: number | null;
            /** Format: int32 */
            discographyEnd?: number | null;
            releaseVersion?: string | null;
        };
        /** @description What an episode release says about the episodes in it. */
        ParsedEpisode: {
            seriesTitle: string;
            seriesTitleInfo: components["schemas"]["SeriesTitleInfo"];
            /** Format: int32 */
            seasonNumber: number;
            episodeNumbers: number[];
            absoluteEpisodeNumbers: number[];
            specialAbsoluteEpisodeNumbers: number[];
            /** @description The air date of a daily episode, `YYYY-MM-DD`. */
            airDate?: string | null;
            fullSeason: boolean;
            isPartialSeason: boolean;
            isMultiSeason: boolean;
            isSeasonExtra: boolean;
            isSplitEpisode: boolean;
            isMiniSeries: boolean;
            special: boolean;
            /** Format: int32 */
            seasonPart: number;
            /** Format: int32 */
            dailyPart?: number | null;
            /** @description The part of the title after the episode numbering. */
            releaseTokens?: string | null;
        };
        /** @description What a film release says about the film. */
        ParsedMovie: {
            /** @description Every title the release names the film by (titles joined by AKA, slashes). */
            titles: string[];
            originalTitle?: string | null;
            /** @description The release title without what the parser ignores (sizes, hashes, sites). */
            simpleReleaseTitle: string;
            /** Format: int32 */
            year?: number | null;
            edition?: string | null;
            imdbId?: string | null;
            /** Format: int64 */
            tmdbId?: number | null;
        };
        /** @description Everything read from one release title. */
        ParsedRelease: {
            kind: components["schemas"]["MediaReleaseKind"];
            /** @description The title as given. */
            releaseTitle: string;
            quality: components["schemas"]["QualityModel"];
            languages: components["schemas"]["ReleaseLanguage"][];
            releaseGroup?: string | null;
            releaseHash?: string | null;
            /** @description What else the title says about the picture and the sound. */
            details: components["schemas"]["ReleaseDetails"];
            movie?: components["schemas"]["ParsedMovie"] | null;
            episode?: components["schemas"]["ParsedEpisode"] | null;
            album?: components["schemas"]["ParsedAlbum"] | null;
        };
        PatternField: {
            value: string;
        };
        /** @description A SQLite restore that waits for the next start. */
        PendingRestore: {
            /** @description File name of the backup the waiting database came from. */
            backup: string;
            /** Format: date-time */
            requestedAt: string;
        };
        /**
         * Format: binary
         * @description The bytes of a picture.
         */
        Picture: string;
        Pong: {
            /** @description Always `OK`. */
            status: string;
        };
        /** @description A term of a release profile that adds to (or takes from) a release's score. */
        PreferredTerm: {
            /** @description A word, or a regular expression written `/.../i`. */
            term: string;
            /** Format: int32 */
            score: number;
        };
        /** @enum {string} */
        Priority: "high" | "normal" | "low";
        /**
         * @description Who can use an indexer.
         * @enum {string}
         */
        Privacy: "public" | "semiPrivate" | "private";
        /**
         * @description One entry of a quality profile: a quality, or a named group of qualities that count as
         *     equal.
         */
        ProfileItem: {
            /**
             * Format: int32
             * @description The id of a group (1000 and up); absent for a single quality.
             */
            id?: number | null;
            /** @description The name of a group. */
            name?: string | null;
            /**
             * Format: int32
             * @description The quality's id within the kind's catalog; absent for a group.
             */
            quality?: number | null;
            /** @description The qualities of a group. */
            items?: components["schemas"]["ProfileItem"][];
            allowed: boolean;
        };
        /**
         * @description How propers and repacks are treated (upstream's `ProperDownloadTypes`).
         * @enum {string}
         */
        ProperDownloadType: "preferAndUpgrade" | "doNotUpgrade" | "doNotPrefer";
        /**
         * @description How a release is downloaded.
         * @enum {string}
         */
        Protocol: "torrent" | "usenet";
        /** @description A provider with what it can do and how it is doing. */
        ProviderStatus: {
            id: string;
            name: string;
            website: string;
            /** @description The kinds of media the provider serves. */
            kinds: components["schemas"]["Kind"][];
            capabilities: components["schemas"]["Capability"][];
            /** @description The hosts the provider is read from. */
            hosts: string[];
            credentials: components["schemas"]["CredentialStatus"][];
            /** @description Every credential the provider requires is set. */
            configured: boolean;
            /** @description Configured, its key not refused, and its last answer not an error. */
            healthy: boolean;
            keyRejected: boolean;
            /** @description The provider has asked us to stay away for now. */
            rateLimited: boolean;
            /** Format: date-time */
            rateLimitedUntil: string | null;
            limit: components["schemas"]["LimitStatus"];
            /** @description The provider asks its clients for a way to reach their operator. */
            asksForContact: boolean;
            /** Format: date-time */
            lastSuccess: string | null;
            lastError: string | null;
            /** Format: date-time */
            lastErrorAt: string | null;
        };
        ProxyInput: {
            name: string;
            implementation: string;
            fields?: components["schemas"]["FieldValue"][];
            tags?: number[];
        };
        /** @description A proxy indexer requests go through. */
        ProxyResource: {
            /** Format: int64 */
            id: number;
            name: string;
            implementation: string;
            fields: components["schemas"]["SchemaField"][];
            tags: number[];
        };
        /** @description What to purge. */
        PurgeRequest: {
            /** @description Only the answers of this provider; of every provider when left out. */
            provider?: string | null;
            class?: components["schemas"]["Class"] | null;
            /** @description Only answers that are past their time. */
            expiredOnly?: boolean;
            /** @description Also the pictures kept in the data directory. */
            images?: boolean;
        };
        /**
         * @description The definition of one quality: its title in names, its weight, and the sizes a release of
         *     it may have per minute of runtime (kilobits per second for music).
         */
        QualityDefinition: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            /** Format: int32 */
            quality: number;
            /** @description The quality's catalog name. */
            qualityName?: string;
            /** @description What the quality is called in names (`{Quality Title}`). */
            title: string;
            /** Format: int32 */
            weight: number;
            /** Format: double */
            minSize?: number | null;
            /** Format: double */
            maxSize?: number | null;
            /** Format: double */
            preferredSize?: number | null;
        };
        /** @description A change to the definition of one quality. */
        QualityDefinitionInput: {
            /** Format: int32 */
            quality: number;
            title: string;
            /** Format: double */
            minSize?: number | null;
            /** Format: double */
            maxSize?: number | null;
            /** Format: double */
            preferredSize?: number | null;
        };
        /**
         * @description The quality of a release or a file: its quality and revision, and how each part of it
         *     was found.
         */
        QualityModel: {
            quality: components["schemas"]["ReleaseQuality"];
            revision: components["schemas"]["Revision"];
            sourceDetection: components["schemas"]["DetectionSource"];
            resolutionDetection: components["schemas"]["DetectionSource"];
            modifierDetection: components["schemas"]["DetectionSource"];
            revisionDetection: components["schemas"]["DetectionSource"];
        };
        /**
         * @description Which qualities are wanted, in which order, until when to upgrade, and how custom formats
         *     count.
         */
        QualityProfile: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            name: string;
            /** @description Whether a release better than what is there is taken in its place. */
            upgradeAllowed: boolean;
            /**
             * Format: int32
             * @description The quality or group id at which upgrading stops.
             */
            cutoff: number;
            /** @description The qualities, lowest first. */
            items: components["schemas"]["ProfileItem"][];
            /**
             * Format: int32
             * @description The least score a release needs.
             */
            minFormatScore: number;
            /**
             * Format: int32
             * @description The score at which upgrading for custom formats stops.
             */
            cutoffFormatScore: number;
            /**
             * Format: int32
             * @description The least by which a release's score must beat what is there to be an upgrade.
             */
            minUpgradeFormatScore: number;
            formatItems: components["schemas"]["FormatScore"][];
            language?: components["schemas"]["ReleaseLanguage"] | null;
        };
        /** @description What is sent to create or change a quality profile. */
        QualityProfileInput: {
            name: string;
            upgradeAllowed?: boolean;
            /** Format: int32 */
            cutoff: number;
            items: components["schemas"]["ProfileItem"][];
            /** Format: int32 */
            minFormatScore?: number;
            /** Format: int32 */
            cutoffFormatScore?: number;
            /** Format: int32 */
            minUpgradeFormatScore?: number;
            /** @description Scores of custom formats; those left out score 0. */
            formatItems?: components["schemas"]["FormatScoreInput"][];
            language?: components["schemas"]["ReleaseLanguage"] | null;
        };
        /**
         * @description Where a video release comes from. Radarr and Sonarr name these differently; both sets are
         *     here, and each catalog uses the ones of its application.
         * @enum {string}
         */
        QualitySource: "unknown" | "cam" | "telesync" | "telecine" | "workprint" | "dvd" | "television" | "televisionRaw" | "web" | "webRip" | "bluray" | "blurayRaw";
        /** @description One entry of the Activity queue. */
        QueueItem: {
            /** Format: int64 */
            id: number;
            /** Format: int64 */
            downloadClientId: number;
            downloadClient: string;
            /** @description The client's id for the download. */
            downloadId: string;
            protocol: components["schemas"]["DownloadProtocol"];
            /** @description The name the client shows. */
            title: string;
            /** @description Mediarr grabbed it; otherwise it was found in Mediarr's category in the client. */
            grabbed: boolean;
            /** Format: int64 */
            grabId: number | null;
            mediaType: string | null;
            /** Format: int64 */
            titleId: number | null;
            titleName: string | null;
            /** Format: int64 */
            versionId: number | null;
            itemIds: number[];
            quality: string | null;
            languages: string[];
            indexer: string | null;
            category: string | null;
            /**
             * Format: int64
             * @description Bytes in all.
             */
            size: number;
            /**
             * Format: int64
             * @description Bytes still to come.
             */
            sizeLeft: number;
            /**
             * Format: int64
             * @description Seconds until it is done, when the client says.
             */
            timeLeft: number | null;
            /** Format: date-time */
            estimatedCompletion: string | null;
            /** Format: double */
            seedRatio: number | null;
            /**
             * Format: date-time
             * @description When it was grabbed, or first seen.
             */
            added: string;
            /** @description The client's state of the download. */
            status: components["schemas"]["DownloadItemStatus"];
            trackedState: components["schemas"]["TrackedState"];
            trackedStatus: components["schemas"]["TrackedStatus"];
            statusMessages: components["schemas"]["StatusMessage"][];
            /** @description What the client says is wrong. */
            errorMessage: string | null;
            outputPath: string | null;
        };
        /** @description Counts for the queue's badge. */
        QueueSummary: {
            /** Format: int64 */
            total: number;
            /** Format: int64 */
            warnings: number;
            /** Format: int64 */
            errors: number;
            /**
             * Format: int64
             * @description Downloads in Mediarr's categories that Mediarr did not grab.
             */
            unknown: number;
        };
        RangeField: {
            /** Format: double */
            min: number;
            /** Format: double */
            max: number;
        };
        /** @description A rating on a scale from 0 to 10, with the number of votes when the provider gives it. */
        Rating: {
            source: string;
            /** Format: double */
            value: number;
            /** Format: int64 */
            votes: number | null;
        };
        /** @description What to refresh. */
        RefreshRequest: {
            /** @description Only the answers of this provider; of every provider when left out. */
            provider?: string | null;
            /** @description Also the answers that are still within their time; only the ones past it when false. */
            all?: boolean;
        };
        /** @description One edition of an album. */
        Release: {
            ids: components["schemas"]["BTreeMap"];
            title: string;
            status: string | null;
            disambiguation: string | null;
            country: string | null;
            releaseDate: string | null;
            events: components["schemas"]["ReleaseEvent"][];
            labels: components["schemas"]["Label"][];
            barcode: string | null;
            packaging: string | null;
            language: string | null;
            artists: components["schemas"]["ArtistCredit"][];
            media: components["schemas"]["Medium"][];
            /** Format: int32 */
            trackCount: number;
            /** Format: int64 */
            durationMs: number | null;
        };
        /**
         * @description Everything a media type's releases are described in: its qualities, languages, sources,
         *     resolutions and modifiers, and the unit and limit of definition sizes.
         */
        ReleaseCatalog: {
            mediaType: string;
            kind: components["schemas"]["MediaReleaseKind"];
            qualities: components["schemas"]["ReleaseQuality"][];
            languages: components["schemas"]["ReleaseLanguage"][];
            sources: components["schemas"]["CatalogOption"][];
            resolutions: components["schemas"]["CatalogOption"][];
            modifiers: components["schemas"]["CatalogOption"][];
            sizeUnit: string;
            /** Format: double */
            sizeLimit: number;
        };
        /** @description One release of a film in one country. */
        ReleaseDate: {
            /** @description ISO 3166 code of the country. */
            country: string;
            kind: components["schemas"]["ReleaseKind"];
            /** Format: date */
            date: string;
            certification: string | null;
            note: string | null;
        };
        /** @description Codecs, sound, HDR and other markers of the title, beyond the quality itself. */
        ReleaseDetails: {
            /** @description For example `x265`, `x264`, `AV1`, `XviD`. */
            videoCodec?: string | null;
            /**
             * Format: int32
             * @description For example `10`.
             */
            videoBitDepth?: number | null;
            /** @description HDR formats named in the title: `DV`, `HDR10`, `HDR10Plus`, `HLG`, `HDR`. */
            hdr: string[];
            /** @description For example `DTS-HD MA`, `TrueHD`, `EAC3`, `AAC`, `FLAC`. */
            audioCodec?: string | null;
            /** @description For example `5.1`, `7.1`, `2.0`. */
            audioChannels?: string | null;
            /** @description For example `Atmos`. */
            audioFeatures: string[];
            /** @description The streaming service the release came from, for example `AMZN`, `NF`. */
            streamingService?: string | null;
            /** @description For example `3D`, `IMAX`, `Remastered`, read for every kind. */
            flags: string[];
            /** @description Hardcoded subtitles named in the title (Radarr's `HardcodedSubs`), for example `KORSUB`. */
            hardcodedSubs?: string | null;
            /** @description Whether the release looks like a sample. */
            sample: boolean;
            /** @description Whether it is a full disc (ISO, BDMV, VIDEO_TS) that cannot be imported. */
            rawDisk: boolean;
            /** @description Whether the title follows scene naming. */
            scene: boolean;
        };
        /** @description Where and when a release came out. */
        ReleaseEvent: {
            country: string | null;
            /** @description A date as far as it is known: a year, a year and month, or a day. */
            date: string | null;
        };
        /** @description The key of a release a search found. */
        ReleaseGrabInput: {
            key: string;
        };
        /**
         * @description How a film was released.
         * @enum {string}
         */
        ReleaseKind: "premiere" | "limitedTheatrical" | "theatrical" | "digital" | "physical" | "television";
        /** @description How a language is written in the API. */
        ReleaseLanguage: {
            /** Format: int32 */
            id: number;
            name: string;
        };
        /** @description A media type that uses the release pipeline, and the kind of its releases. */
        ReleaseMediaType: {
            mediaType: string;
            kind: components["schemas"]["MediaReleaseKind"];
            label: string;
        };
        /**
         * @description Words a release must contain, must not contain, or is preferred for, for the titles with a
         *     tag in common with it (all titles when it has no tags), on one indexer or all.
         */
        ReleaseProfile: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            name: string;
            enabled: boolean;
            /**
             * @description The release must contain at least one of these. A term written `/.../` is a regular
             *     expression; a plain term is matched without regard to case.
             */
            required: string[];
            /** @description The release must contain none of these. */
            ignored: string[];
            preferred: components["schemas"]["PreferredTerm"][];
            /** @description Whether the `{Preferred Words}` naming token includes the preferred terms that matched. */
            includePreferredWhenRenaming: boolean;
            /**
             * Format: int64
             * @description The indexer the profile is limited to; none for all.
             */
            indexerId?: number | null;
            tags: number[];
        };
        /** @description What is sent to create or change a release profile. */
        ReleaseProfileInput: {
            name?: string;
            enabled?: boolean;
            required?: string[];
            ignored?: string[];
            preferred?: components["schemas"]["PreferredTerm"][];
            includePreferredWhenRenaming?: boolean;
            /** Format: int64 */
            indexerId?: number | null;
            tags?: number[];
        };
        /** @description One quality of a catalog. */
        ReleaseQuality: {
            /** Format: int32 */
            id: number;
            name: string;
            source: components["schemas"]["QualitySource"];
            /**
             * Format: int32
             * @description Lines of the picture; 0 when unknown or not video.
             */
            resolution: number;
            modifier: components["schemas"]["Modifier"];
        };
        /** @description A release found by a search, with the indexer that found it. */
        ReleaseResource: components["schemas"]["IndexerRelease"] & {
            /** Format: int64 */
            indexerId: number;
            indexer: string;
            protocol: components["schemas"]["Protocol"];
            privacy: components["schemas"]["Privacy"];
            /** Format: int32 */
            indexerPriority: number;
            /** Format: int64 */
            age: number;
            /** Format: double */
            ageHours: number;
            /** Format: int32 */
            leechers?: number | null;
            /** @description The address the file is fetched through Mediarr, for the search page and feed clients. */
            proxiedDownloadUrl?: string | null;
            fileName: string;
        };
        /** @description What to search for. */
        ReleaseSearchRequest: {
            /** Format: int64 */
            titleId: number;
            /**
             * Format: int64
             * @description The version releases are for; the title's first version when left out.
             */
            versionId?: number | null;
            /** @description Episodes or albums of the title; empty searches for the whole title. */
            itemIds?: number[];
        };
        /**
         * @description Where a release that is grabbed was found.
         * @enum {string}
         */
        ReleaseSource: "unknown" | "rss" | "search" | "userInvokedSearch" | "interactiveSearch" | "releasePush";
        /** @description One remote path mapping. */
        RemotePathMapping: {
            /** Format: int64 */
            id: number;
            /** @description The host of a download client, as it is given in the client's settings. */
            host: string;
            /** @description The folder as the client names it. */
            remotePath: string;
            /** @description The same folder as this machine names it. */
            localPath: string;
        };
        /** @description A mapping as it is added or changed. */
        RemotePathMappingInput: {
            /** @description The host exactly as it is given in the download client's settings. */
            host: string;
            /** @description The folder as the download client names it. */
            remotePath: string;
            /** @description The same folder as this machine names it. It must exist. */
            localPath: string;
        };
        RenameInput: {
            /** @description The files to rename; every file of the title when empty. */
            fileIds?: number[];
        };
        /** @description A file whose name differs from what the naming settings make of it. */
        RenamePreview: {
            /** Format: int64 */
            titleId: number;
            /** Format: int64 */
            versionId: number;
            /** Format: int64 */
            fileId: number;
            itemIds: number[];
            /** @description Below the version's folder, now. */
            existingPath: string;
            /** @description Below the version's folder, once renamed. */
            newPath: string;
        };
        /**
         * @description When the folders of titles are scanned again after their metadata was refreshed.
         * @enum {string}
         */
        RescanAfterRefresh: "always" | "afterManual" | "never";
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
        /** @description Which copy of a release this is: version 2 is a proper or repack, `real` counts REAL tags. */
        Revision: {
            /** Format: int32 */
            version: number;
            /** Format: int32 */
            real: number;
            isRepack: boolean;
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
        /** @description What a scan of a version's folder found. */
        ScanResult: {
            /** Format: int64 */
            titleId: number;
            /** Format: int64 */
            versionId: number;
            /** @description Files added to the record. */
            added: string[];
            /** @description Files of the record no longer on disk. */
            missing: string[];
            /** @description Files analysed again. */
            updated: string[];
            /** @description Files that were not added, with why. */
            skipped: string[];
            /** @description The folder does not exist. */
            folderMissing: boolean;
        };
        /** @description A name the release scene uses for a series. */
        SceneName: {
            title: string;
            /**
             * Format: int32
             * @description The season the name is used for; none when it is used for all of them.
             */
            season: number | null;
            source: string;
        };
        /** @description How one episode is numbered by the release scene. */
        SceneNumber: {
            /** Format: int32 */
            season: number;
            /** Format: int32 */
            episode: number;
            /** Format: int32 */
            absolute: number | null;
            /** Format: int32 */
            sceneSeason: number;
            /** Format: int32 */
            sceneEpisode: number;
            /** Format: int32 */
            sceneAbsolute: number | null;
        };
        /** @description A setting an indexer asks for. */
        SchemaField: {
            name: string;
            label: string;
            /**
             * @description `textbox`, `password`, `number`, `checkbox`, `select`, `multiselect` (its value a list of
             *     option values) or `info`.
             */
            type: string;
            value: unknown;
            options?: components["schemas"]["FieldOption"][];
            helpText?: string | null;
            advanced: boolean;
            /** @description A secret, shown as dots and left out of logs. */
            secret: boolean;
        };
        /** @description A release from search results to send to a download client. */
        SearchGrab: {
            /** @description The release as the search gave it. */
            release: components["schemas"]["ReleaseResource"];
            /**
             * Format: int64
             * @description Use this download client instead of choosing one by protocol and priority.
             */
            downloadClientId?: number | null;
        };
        /** @description Several releases from search results to send to download clients. */
        SearchGrabBulk: {
            releases: components["schemas"]["ReleaseResource"][];
            /** Format: int64 */
            downloadClientId?: number | null;
        };
        /** @description What became of one release of a bulk grab. */
        SearchGrabOutcome: {
            title: string;
            grab: components["schemas"]["GrabResult"] | null;
            /** @description Why it was not sent. */
            error: string | null;
        };
        /**
         * @description Why a search is made: it decides which indexers take part.
         * @enum {string}
         */
        SearchMode: "interactive" | "automatic" | "rss";
        /**
         * @description The parameters an indexer takes for one kind of search.
         * @enum {string}
         */
        SearchParam: "q" | "season" | "ep" | "imdbId" | "tvdbId" | "tmdbId" | "rId" | "tvMazeId" | "traktId" | "doubanId" | "year" | "genre" | "album" | "artist" | "label" | "track" | "title" | "author" | "publisher" | "imdbTitle" | "imdbYear";
        /** @description A search, as Newznab clients and the search page ask for one. */
        SearchQuery: {
            kind?: components["schemas"]["SearchType"];
            term?: string | null;
            categories?: number[];
            /** Format: int32 */
            limit?: number | null;
            /** Format: int32 */
            offset?: number | null;
            /** Format: int32 */
            season?: number | null;
            episode?: string | null;
            imdbId?: string | null;
            /** Format: int64 */
            tvdbId?: number | null;
            /** Format: int64 */
            rageId?: number | null;
            /** Format: int64 */
            tvmazeId?: number | null;
            /** Format: int64 */
            traktId?: number | null;
            /** Format: int64 */
            tmdbId?: number | null;
            /** Format: int64 */
            doubanId?: number | null;
            /** Format: int32 */
            year?: number | null;
            genre?: string | null;
            album?: string | null;
            artist?: string | null;
            label?: string | null;
            track?: string | null;
            title?: string | null;
            author?: string | null;
            publisher?: string | null;
            /** @description A person searching, who wants to see releases without size or category too. */
            interactive?: boolean;
        };
        /** @description A search across indexers. */
        SearchRequest: {
            query: components["schemas"]["SearchQuery"];
            /** @description The indexers to ask; empty asks every enabled one. */
            indexerIds?: number[];
            mode?: components["schemas"]["SearchMode"];
        };
        /** @description The releases of a search across indexers. */
        SearchResults: {
            releases: components["schemas"]["ReleaseResource"][];
            indexers: components["schemas"]["IndexerOutcome"][];
        };
        /**
         * @description The kind of search, in Newznab's terms.
         * @enum {string}
         */
        SearchType: "search" | "tvsearch" | "movie" | "music" | "book";
        /** @description A release an interactive search found, with what the engine decided about it. */
        SearchedRelease: {
            /** @description Grabs this release (POST /release/grab) for the next half hour. */
            key: string;
            approved: boolean;
            temporarilyRejected: boolean;
            decision: components["schemas"]["DecisionOutcome"];
        };
        /** @description One season of a series. */
        Season: {
            /**
             * Format: int32
             * @description 0 is the season of specials.
             */
            number: number;
            title: string | null;
            overview: string | null;
            /** Format: date */
            airDate: string | null;
            /** Format: int32 */
            episodeCount: number | null;
            ids: components["schemas"]["BTreeMap"];
            images: components["schemas"]["Image"][];
        };
        /** @description How long a torrent is to be seeded. */
        SeedGoals: {
            /**
             * Format: double
             * @description Upload this many times the size of the torrent.
             */
            ratio?: number | null;
            /**
             * Format: int64
             * @description Seed for this many minutes.
             */
            seedTime?: number | null;
        };
        /** @description A series with its seasons and episodes. */
        Series: {
            /** @description Identifiers of the series at every provider that knows it, by scheme (`tvdb`, `tmdb`, `imdb`, `tvmaze`, `tvrage`). */
            ids: components["schemas"]["BTreeMap"];
            title: string;
            originalTitle: string | null;
            originalLanguage: string | null;
            originalCountry: string | null;
            overview: string | null;
            /** @description The state of the series as the provider words it, for example `Continuing` or `Ended`. */
            status: string | null;
            /** Format: date */
            firstAired: string | null;
            /** Format: date */
            lastAired: string | null;
            /** Format: int32 */
            year: number | null;
            /**
             * Format: int32
             * @description Usual length of an episode in minutes.
             */
            runtime: number | null;
            /** @description Time of day of the first showing, in the network's own time zone. */
            airTime: string | null;
            airDays: string[];
            networks: components["schemas"]["Company"][];
            certifications: components["schemas"]["Certification"][];
            genres: string[];
            ratings: components["schemas"]["Rating"][];
            /** Format: double */
            popularity: number | null;
            website: string | null;
            alternateTitles: components["schemas"]["AlternateTitle"][];
            translations: components["schemas"]["Translation"][];
            images: components["schemas"]["Image"][];
            seasons: components["schemas"]["Season"][];
            episodes: components["schemas"]["Episode"][];
            credits: components["schemas"]["Credit"][];
            sources: string[];
        };
        /** @description How the series title of an episode release breaks down. */
        SeriesTitleInfo: {
            title: string;
            titleWithoutYear: string;
            /** Format: int32 */
            year?: number | null;
            /** @description Every title the release names the series by. */
            allTitles: string[];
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
        /**
         * @description The settings of the gateway as the user sees them: every media type that has metadata
         *     with the order in force for it, whether the user set it or the type declared it.
         */
        SettingsView: {
            /**
             * @description How the operator of this installation can be reached, sent to providers that ask for
             *     it: an e-mail address or the address of a page. Empty to send none.
             */
            contact: string;
            /**
             * Format: int64
             * @description The longest a request waits for a provider's rate limit, in seconds, before the next
             *     provider or the cache is used instead. At most 120.
             */
            longestWaitSeconds: number;
            /**
             * @description The order of providers for each media type, by the identifier of the type. A type
             *     that is left out goes back to the order it declared.
             */
            sources: {
                [key: string]: components["schemas"]["SourceOrder"];
            };
            cache: components["schemas"]["CacheLimits"];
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
        /** @description The providers one media type takes its metadata from, each list in order of preference. */
        SourceOrder: {
            /**
             * @description Providers of search, lookup and details. The first that knows a title supplies it;
             *     the ones after it fill what it left empty.
             */
            lookup: string[];
            /** @description Providers of artwork. */
            artwork: string[];
            /** @description Providers of scene and anime numbering. */
            mappings: string[];
        };
        /** @description What one provider contributed to an answer, or why it did not. */
        SourceReport: {
            provider: string;
            outcome: components["schemas"]["Outcome"];
            /** @description More about the outcome, in words. */
            detail: string | null;
            /** @description The provider's part was served from the cache after it had expired. */
            stale: boolean;
            /**
             * Format: date-time
             * @description Since when the provider's part has been out of date.
             */
            staleSince: string | null;
            /**
             * Format: date-time
             * @description When the oldest part taken from this provider was fetched.
             */
            fetchedAt: string | null;
        };
        /** @description Queries and grabs by where they came from. */
        SourceStats: {
            source: string;
            /** Format: int64 */
            numberOfQueries: number;
            /** Format: int64 */
            numberOfGrabs: number;
        };
        Stats: {
            indexers: components["schemas"]["IndexerStats"][];
            sources: components["schemas"]["SourceStats"][];
        };
        /**
         * @description Where a command is in its life.
         *
         *     A command only ever moves forward: from `queued` to `started` to one of the final values,
         *     or from `queued` straight to `cancelled`. Nothing moves it back.
         * @enum {string}
         */
        Status: "queued" | "started" | "completed" | "failed" | "cancelled" | "stopped" | "orphaned";
        /** @description Something said about a tracked download, with details. */
        StatusMessage: {
            title: string;
            messages: string[];
        };
        /** @description A quality as it is stored and accepted: the id within the kind's catalog and the revision. */
        StoredQuality: {
            /** Format: int32 */
            quality: number;
            revision?: components["schemas"]["Revision"];
        };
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
        /**
         * @description How tags change in a bulk change.
         * @enum {string}
         */
        TagChange: "add" | "remove" | "replace";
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
        /** @description One thing a test of a client found wrong. */
        TestFailure: {
            /** @description The setting it is about, when it is about one. */
            field: string | null;
            message: string;
            /** @description It works, but not as well as it could. */
            warning: boolean;
            /** @description More on what to do about it. */
            detail: string | null;
        };
        /** @description The outcome of testing one saved indexer. */
        TestOutcome: components["schemas"]["IndexerTestResult"] & {
            /** Format: int64 */
            id: number;
        };
        /** @description What became of testing a provider. */
        TestResult: {
            /** @description The provider answered and accepted the credentials. */
            ok: boolean;
            /** @description What the provider said, or why it could not be asked. */
            message: string;
            provider: components["schemas"]["ProviderStatus"];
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
            /** @description The title's identifiers at metadata providers, by provider. */
            links: {
                [key: string]: string;
            };
            versions: components["schemas"]["Version"][];
        };
        /**
         * @description One title in full. Exactly one of `movie`, `series` and `artist` is set: the one of the
         *     media type's kind.
         */
        TitleAnswer: {
            movie: components["schemas"]["Movie"] | null;
            series: components["schemas"]["Series"] | null;
            artist: components["schemas"]["Artist"] | null;
            freshness: components["schemas"]["Freshness"];
        };
        TitleDetail: components["schemas"]["Title"] & {
            items: components["schemas"]["Item"][];
        };
        /** @description How much of a title is on disk. */
        TitleStats: {
            /** Format: int64 */
            titleId: number;
            /** Format: int64 */
            fileCount: number;
            /**
             * Format: int64
             * @description Bytes.
             */
            sizeOnDisk: number;
            /** @description Versions that have at least one media file. */
            versionsWithFiles: number[];
            /** @description Items that have a file, by version. */
            itemsWithFiles: {
                [key: string]: number[];
            };
            releaseGroups: string[];
        };
        /** @description One track of one medium. */
        Track: {
            /** @description Identifiers of the track (`musicbrainz`) and of the recording on it (`recording`). */
            ids: components["schemas"]["BTreeMap"];
            title: string;
            /** @description The number as printed, for example `A2`. */
            number: string;
            /**
             * Format: int32
             * @description Position on its medium, from 1.
             */
            position: number;
            /** Format: int64 */
            durationMs: number | null;
            artists: components["schemas"]["ArtistCredit"][];
        };
        /**
         * @description Where a download is in Mediarr's handling.
         * @enum {string}
         */
        TrackedState: "downloading" | "importBlocked" | "importPending" | "importing" | "imported" | "failedPending" | "failed" | "ignored";
        /**
         * @description How a tracked download is doing.
         * @enum {string}
         */
        TrackedStatus: "ok" | "warning" | "error";
        /** @description Title and overview in one language. */
        Translation: {
            language: string;
            title: string | null;
            overview: string | null;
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
            /**
             * Format: int64
             * @description The quality profile the version uses from now on.
             */
            profileId?: number | null;
            monitored?: boolean | null;
            /**
             * @description Settings to change. Those given replace the stored ones of the same name; the others
             *     stay as they are.
             */
            data?: unknown;
            /** @description The tags the version carries from now on. */
            tags?: number[] | null;
        };
        /** @description Something the library wants: a whole title's version, or an item of it. */
        WantedEntry: {
            title: components["schemas"]["Title"];
            /** Format: int64 */
            versionId: number;
            versionName: string;
            item: components["schemas"]["Item"] | null;
            /** @description The files there are (for cutoff unmet). */
            files: components["schemas"]["MediaFile"][];
            /** @description It is far enough along its release to be looked for. */
            available: boolean;
            /** @description The date it came out or comes out, `yyyy-MM-dd`. */
            releaseDate: string | null;
        };
        YearField: {
            /** Format: int32 */
            min: number;
            /** Format: int32 */
            max: number;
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
    listAppProfiles: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The app profiles */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AppProfile"][];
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
    createAppProfile: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AppProfileInput"];
            };
        };
        responses: {
            /** @description The new app profile */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AppProfile"];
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
    appProfileSchema: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The defaults */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AppProfileInput"];
                };
            };
        };
    };
    getAppProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the app profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The app profile */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AppProfile"];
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
    updateAppProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the app profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AppProfileInput"];
            };
        };
        responses: {
            /** @description The changed app profile */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AppProfile"];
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
    deleteAppProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the app profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted */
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
    listAutoTags: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The rules */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutoTag"][];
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
    createAutoTag: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AutoTagInput"];
            };
        };
        responses: {
            /** @description The rule as saved */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutoTag"];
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
    applyAutoTags: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ApplyAutoTags"];
            };
        };
        responses: {
            /** @description What changed */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutoTagsApplied"];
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
    getAutoTagSchema: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The kinds of condition */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutoTagConditionSchema"][];
                };
            };
        };
    };
    getAutoTag: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the rule */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The rule */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutoTag"];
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
    updateAutoTag: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the rule */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AutoTagInput"];
            };
        };
        responses: {
            /** @description The rule as saved */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutoTag"];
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
    deleteAutoTag: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the rule */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The rule is gone */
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
    listBlocklist: {
        parameters: {
            query?: {
                /** @description Page to return, counted from 1. */
                page?: number;
                /** @description Entries per page, at most 1000. */
                pageSize?: number;
                /** @description Only releases of titles of this media type. */
                mediaType?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description One page of the blocklist */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_BlocklistItem"];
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
    removeFromBlocklist: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["BlocklistRemoval"];
            };
        };
        responses: {
            /** @description How many were removed */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BlocklistRemoved"];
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
    clearBlocklist: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description How many were removed */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BlocklistRemoved"];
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
    deleteBlocklistEntry: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the entry */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The entry is gone */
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
    calendar: {
        parameters: {
            query?: {
                /** @description First day, `yyyy-MM-dd`; today when left out. */
                start?: string;
                /** @description Last day, `yyyy-MM-dd`; a week after the first when left out. */
                end?: string;
                /** @description Only this media type. */
                mediaType?: string;
                /** @description Also what is not monitored. */
                unmonitored?: boolean;
                /** @description Only titles with one of these tags (comma-separated ids). */
                tags?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The entries, by date */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CalendarEntry"][];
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
    calendarFeed: {
        parameters: {
            query?: {
                /** @description First day, `yyyy-MM-dd`; today when left out. */
                start?: string;
                /** @description Last day, `yyyy-MM-dd`; a week after the first when left out. */
                end?: string;
                /** @description Only this media type. */
                mediaType?: string;
                /** @description Also what is not monitored. */
                unmonitored?: boolean;
                /** @description Only titles with one of these tags (comma-separated ids). */
                tags?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The feed */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "text/calendar": components["schemas"]["CalendarFeed"];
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
    listCollections: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The collections */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MovieCollection"][];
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
    editCollections: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MovieCollectionBulkChange"];
            };
        };
        responses: {
            /** @description The collections as they are now */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MovieCollection"][];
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
    getCollection: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the collection */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The collection */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MovieCollection"];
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
    updateCollection: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the collection */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MovieCollectionChange"];
            };
        };
        responses: {
            /** @description The collection as it is now */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MovieCollection"];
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
    deleteCollection: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the collection */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The collection is gone */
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
    refreshCollection: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the collection */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The collection as it is now */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MovieCollection"];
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
    listCustomFilters: {
        parameters: {
            query?: {
                /** @description Only the filters of this list, for example `history`. */
                screen?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The filters */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CustomFilter"][];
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
    createCustomFilter: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CustomFilterInput"];
            };
        };
        responses: {
            /** @description The filter as saved */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CustomFilter"];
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
    getCustomFilter: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the filter */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The filter */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CustomFilter"];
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
    updateCustomFilter: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the filter */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CustomFilterInput"];
            };
        };
        responses: {
            /** @description The filter as saved */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CustomFilter"];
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
    deleteCustomFilter: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the filter */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The filter is gone */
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
    listCustomFormats: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The formats */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CustomFormat"][];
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
    createCustomFormat: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CustomFormatInput"];
            };
        };
        responses: {
            /** @description The new format */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CustomFormat"];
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
    deleteCustomFormats: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CustomFormatIds"];
            };
        };
        responses: {
            /** @description Deleted */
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
    importCustomFormats: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** @description A custom format, or a list of them, as exported */
        requestBody: {
            content: {
                "application/json": Record<string, never>;
            };
        };
        responses: {
            /** @description The new formats */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CustomFormat"][];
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
    customFormatSchema: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The conditions */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CustomFormatConditionSchema"][];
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
    getCustomFormat: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the format */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The format */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CustomFormat"];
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
    updateCustomFormat: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the format */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CustomFormatInput"];
            };
        };
        responses: {
            /** @description The changed format */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CustomFormat"];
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
    deleteCustomFormat: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the format */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted */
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
    exportCustomFormat: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the format */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The format as exported */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": Record<string, never>;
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
    listDelayProfiles: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The profiles */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DelayProfile"][];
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
    createDelayProfile: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DelayProfileInput"];
            };
        };
        responses: {
            /** @description The new profile */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DelayProfile"];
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
    getDelayProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The profile */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DelayProfile"];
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
    updateDelayProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DelayProfileInput"];
            };
        };
        responses: {
            /** @description The changed profile */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DelayProfile"];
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
    deleteDelayProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted */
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
    reorderDelayProfile: {
        parameters: {
            query?: {
                /** @description The profile it comes right after; left out, it goes first. */
                after?: number;
            };
            header?: never;
            path: {
                /** @description Id of the profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The profiles in their new order */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DelayProfile"][];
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
    grabRelease: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["GrabRequest"];
            };
        };
        responses: {
            /** @description The grab */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["GrabResult"];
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
            /** @description `safe_mode`: safe mode is on, and this would change something in a download client. */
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
            /**
             * @description `unavailable`: the download client, or the indexer the release is on, could not be
             *     reached, refused the credentials or answered with an error. The message says which.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listDownloadClients: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The clients */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DownloadClientView"][];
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
    createDownloadClient: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DownloadClientInput"];
            };
        };
        responses: {
            /** @description The client */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DownloadClientView"];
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
    listDownloadClientKinds: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The kinds */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DownloadClientKind"][];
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
    testDownloadClient: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DownloadClientInput"];
            };
        };
        responses: {
            /** @description What the test found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DownloadClientTest"];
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
    getDownloadClient: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the client */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The client */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DownloadClientView"];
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
    updateDownloadClient: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the client */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DownloadClientInput"];
            };
        };
        responses: {
            /** @description The client */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DownloadClientView"];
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
    deleteDownloadClient: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the client */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The client is gone */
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
    testStoredDownloadClient: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the client */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DownloadClientInput"];
            };
        };
        responses: {
            /** @description What the test found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DownloadClientTest"];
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
    listImportListExclusions: {
        parameters: {
            query?: {
                /** @description Page to return, counted from 1. */
                page?: number;
                /** @description Exclusions per page, at most 1000. */
                pageSize?: number;
                /** @description Only exclusions of this media type. */
                mediaType?: string;
                /** @description Only titles that contain this text. */
                search?: string;
                /** @description `title`, `year` or `createdAt`; `title` when left out. */
                sortBy?: string;
                /** @description Largest first. */
                descending?: boolean;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description One page of exclusions */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_ImportListExclusionResource"];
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
    createImportListExclusion: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListExclusionInput"];
            };
        };
        responses: {
            /** @description The exclusion */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListExclusionResource"];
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
    bulkCreateImportListExclusions: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListExclusionInput"][];
            };
        };
        responses: {
            /** @description The exclusions */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListExclusionResource"][];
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
    bulkDeleteImportListExclusions: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListIds"];
            };
        };
        responses: {
            /** @description How many went */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListExclusionsRemoved"];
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
    getImportListExclusion: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the exclusion */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The exclusion */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListExclusionResource"];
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
    updateImportListExclusion: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the exclusion */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListExclusionInput"];
            };
        };
        responses: {
            /** @description The exclusion */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListExclusionResource"];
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
    deleteImportListExclusion: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the exclusion */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The exclusion is gone */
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
    getMediaFile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the media file */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The file */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaFile"];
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
    deleteMediaFile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the media file */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The file is gone */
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
    indexerHistory: {
        parameters: {
            query?: {
                page?: number;
                pageSize?: number;
                /** @description Indexer ids, separated by commas. */
                indexerIds?: string;
                /** @description `query`, `rss`, `grab` or `auth`. */
                eventType?: string;
                successful?: boolean;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description A page of the history */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["HistoryPage"];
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
    historyOfIndexer: {
        parameters: {
            query: {
                indexerId: number;
                eventType?: string;
                limit?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The entries */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["HistoryRecord"][];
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
    indexerHistorySince: {
        parameters: {
            query: {
                /** @description RFC 3339. */
                date: string;
                eventType?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The entries */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["HistoryRecord"][];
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
    listImportLists: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The lists */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListResource"][];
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
    createImportList: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListInput"];
            };
        };
        responses: {
            /** @description The list */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListResource"];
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
    importListAction: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The action */
                name: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListActionRequest"];
            };
        };
        responses: {
            /** @description What the action found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListActionResult"];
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
    bulkUpdateImportLists: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListBulkChange"];
            };
        };
        responses: {
            /** @description The lists */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListResource"][];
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
    bulkDeleteImportLists: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListIds"];
            };
        };
        responses: {
            /** @description Removed */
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
    listImportListTitles: {
        parameters: {
            query: {
                /** @description The media type. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The titles */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListTitleResource"][];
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
    getImportListSchema: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The kinds and media types */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListSchema"];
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
    syncImportLists: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListSyncRequest"];
            };
        };
        responses: {
            /** @description The command that does it */
            201: {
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
    testImportList: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListInput"];
            };
        };
        responses: {
            /** @description What the test found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListTestResult"];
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
    testAllImportLists: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description How each test went */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListTestResult"][];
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
    getImportList: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the list */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The list */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListResource"];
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
    updateImportList: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the list */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListInput"];
            };
        };
        responses: {
            /** @description The list */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListResource"];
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
    deleteImportList: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the list */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The list is gone */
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
    testStoredImportList: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the list */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ImportListInput"];
            };
        };
        responses: {
            /** @description What the test found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportListTestResult"];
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
    listIndexers: {
        parameters: {
            query?: {
                /** @description Only the enabled indexers this media type searches: those with a category it uses. */
                mediaType?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The indexers */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IndexerResource"][];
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
    createIndexer: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["IndexerInput"];
            };
        };
        responses: {
            /** @description The new indexer */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IndexerResource"];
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
    indexerAction: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The action */
                name: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["IndexerInput"];
            };
        };
        responses: {
            /** @description What the action found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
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
    bulkUpdateIndexers: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["BulkChange"];
            };
        };
        responses: {
            /** @description The changed indexers */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IndexerResource"][];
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
    bulkDeleteIndexers: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["Ids"];
            };
        };
        responses: {
            /** @description Deleted */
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
    indexerCategories: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The standard categories */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Category"][];
                };
            };
        };
    };
    indexerSchema: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description What can be added */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IndexerSchema"][];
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
    testIndexer: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["IndexerInput"];
            };
        };
        responses: {
            /** @description How the test went */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IndexerTestResult"];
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
    testAllIndexers: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description How each test went */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TestOutcome"][];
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
    getIndexer: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the indexer */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The indexer */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IndexerResource"];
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
    updateIndexer: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the indexer */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["IndexerInput"];
            };
        };
        responses: {
            /** @description The changed indexer */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IndexerResource"];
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
    deleteIndexer: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the indexer */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted */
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
    downloadRelease: {
        parameters: {
            query: {
                /** @description The link, as the search results give it. */
                link: string;
                sig: string;
                /** @description The name to save the file as. */
                file?: string;
            };
            header?: never;
            path: {
                /** @description Id of the indexer */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The torrent or NZB file */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/octet-stream": number[];
                };
            };
            /** @description A redirect to the magnet link */
            302: {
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
    indexerNewznab: {
        parameters: {
            query: {
                /** @description The function: caps, search, tvsearch, movie, music or book */
                t: string;
                /** @description Search terms */
                q?: string;
                /** @description Category ids, separated by commas */
                cat?: string;
            };
            header?: never;
            path: {
                /** @description Id of the indexer */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Capabilities or results, in XML */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/rss+xml": string;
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
        };
    };
    testSavedIndexer: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the indexer */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description How the test went */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IndexerTestResult"];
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
    listIndexerProxies: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The indexer proxies */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ProxyResource"][];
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
    createIndexerProxy: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ProxyInput"];
            };
        };
        responses: {
            /** @description The new proxy */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ProxyResource"];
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
    indexerProxyAction: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The action */
                name: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ProxyInput"];
            };
        };
        responses: {
            /** @description Nothing */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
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
    indexerProxySchema: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description What can be added */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ProxyResource"][];
                };
            };
        };
    };
    testIndexerProxy: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ProxyInput"];
            };
        };
        responses: {
            /** @description How the test went */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IndexerTestResult"];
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
    testAllIndexerProxies: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description How each test went */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TestOutcome"][];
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
    getIndexerProxy: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the proxy */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The proxy */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ProxyResource"];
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
    updateIndexerProxy: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the proxy */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ProxyInput"];
            };
        };
        responses: {
            /** @description The changed proxy */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ProxyResource"];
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
    deleteIndexerProxy: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the proxy */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted */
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
    testSavedIndexerProxy: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the proxy */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description How the test went */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IndexerTestResult"];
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
    indexerStats: {
        parameters: {
            query?: {
                /** @description Start of the period (RFC 3339). */
                startDate?: string;
                /** @description End of the period (RFC 3339). */
                endDate?: string;
                /** @description Indexer ids, separated by commas. */
                indexers?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The statistics */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Stats"];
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
    indexerStatuses: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Statuses of failing indexers */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IndexerStatus"][];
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
    manualImportCandidates: {
        parameters: {
            query?: {
                /** @description A folder or file on this machine. */
                folder?: string;
                /** @description A download whose files to list. */
                downloadId?: string;
                /** @description The title the files are of, when it is known. */
                titleId?: number;
                /** @description The media type the files are of; every one the pipeline handles when left out. */
                mediaType?: string;
                /** @description Leave out files already in the library. */
                filterExistingFiles?: boolean;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The files found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ManualImportCandidate"][];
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
    manualImport: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ManualImportRequest"];
            };
        };
        responses: {
            /** @description What became of each file */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportFileResult"][];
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
    listMediaHistory: {
        parameters: {
            query?: {
                /** @description Page to return, counted from 1. */
                page?: number;
                /** @description Records per page, at most 1000. */
                pageSize?: number;
                mediaType?: string;
                titleId?: number;
                versionId?: number;
                /** @description Only records of this kind. */
                eventType?: components["schemas"]["HistoryEventType"];
                downloadId?: string;
                /** @description Oldest first instead of newest first. */
                ascending?: boolean;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description One page of the history */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_MediaHistoryRecord"];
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
    listMediaHistorySince: {
        parameters: {
            query: {
                /** @description Records from this moment on (RFC 3339). */
                date: string;
                eventType?: components["schemas"]["HistoryEventType"];
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The records */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaHistoryRecord"][];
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
    listMediaHistoryOfTitle: {
        parameters: {
            query?: {
                eventType?: components["schemas"]["HistoryEventType"];
            };
            header?: never;
            path: {
                /** @description Id of the title */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The records */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaHistoryRecord"][];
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
    getMediaHistoryRecord: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the record */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The record */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaHistoryRecord"];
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
    markMediaHistoryFailed: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the record of the grab */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The record that was marked */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaHistoryRecord"];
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
    getMetadataCache: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The cache */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CacheStatistics"];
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
    purgeMetadataCache: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PurgeRequest"];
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
    refreshMetadataCache: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["RefreshRequest"];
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
    listMetadataConsumers: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The writers */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MetadataConsumer"][];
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
    getMetadataConsumerSchema: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The writers' fields */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MetadataConsumerSchema"][];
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
    getMetadataConsumer: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the writer */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The writer */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MetadataConsumer"];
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
    updateMetadataConsumer: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the writer */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MetadataConsumerInput"];
            };
        };
        responses: {
            /** @description The writer */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MetadataConsumer"];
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
    getMetadataImage: {
        parameters: {
            query: {
                /**
                 * @description The address a provider gives the picture under (`url` of an image). It must be an
                 *     https address on a picture host of a metadata provider.
                 */
                url: string;
                /**
                 * @description The height to have it at: 35, 70, 180, 250, 360 or 500 pixels. Its own size when left
                 *     out. A picture is never made larger than it is.
                 */
                height?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The picture, as JPEG, PNG or WebP */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "image/*": components["schemas"]["Picture"];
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
            /**
             * @description `unavailable`: no provider that could answer could be asked, and nothing of theirs is in
             *     the cache: none has a key, their keys were refused, they asked to be left alone for now,
             *     or they cannot be reached. The message says which and why.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listMetadataMediaTypes: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The media types that have metadata */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaSources"][];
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
    listMetadataProviders: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The providers */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ProviderStatus"][];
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
    getMetadataProvider: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Short name of the provider, for example `tmdb` */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The provider */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ProviderStatus"];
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
    setMetadataCredentials: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Short name of the provider, for example `tmdb` */
                id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CredentialsChange"];
            };
        };
        responses: {
            /** @description The provider with its credentials as they are now */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ProviderStatus"];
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
    testMetadataProvider: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Short name of the provider, for example `tmdb` */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description What became of the test */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TestResult"];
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
    getMetadataSettings: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The settings */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SettingsView"];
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
    putMetadataSettings: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SettingsView"];
            };
        };
        responses: {
            /** @description The settings as they are now */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SettingsView"];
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
    getMetadataAlbum: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the media type, for example `artist` */
                mediaType: string;
                /** @description Which provider's identifier `id` is, for example `musicbrainz` */
                source: string;
                /** @description The identifier of the album (a release group, for MusicBrainz) */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The album */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AlbumAnswer"];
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
            /**
             * @description `unavailable`: no provider that could answer could be asked, and nothing of theirs is in
             *     the cache: none has a key, their keys were refused, they asked to be left alone for now,
             *     or they cannot be reached. The message says which and why.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getMetadataArtwork: {
        parameters: {
            query?: {
                /** @description `title` for pictures of the title; `item` for those of an item below it (an album). */
                scope?: "title" | "item";
            };
            header?: never;
            path: {
                /** @description Id of the media type, for example `movie` */
                mediaType: string;
                /** @description Which provider's identifier `id` is, for example `tmdb`, or `imdb` */
                source: string;
                /** @description The identifier */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The pictures, perhaps none */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ArtworkAnswer"];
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
            /**
             * @description `unavailable`: no provider that could answer could be asked, and nothing of theirs is in
             *     the cache: none has a key, their keys were refused, they asked to be left alone for now,
             *     or they cannot be reached. The message says which and why.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getMetadataCredits: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the media type, for example `movie` */
                mediaType: string;
                /** @description Which provider's identifier `id` is, for example `tmdb`, or `imdb` */
                source: string;
                /** @description The identifier */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The people, perhaps none */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CreditsAnswer"];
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
            /**
             * @description `unavailable`: no provider that could answer could be asked, and nothing of theirs is in
             *     the cache: none has a key, their keys were refused, they asked to be left alone for now,
             *     or they cannot be reached. The message says which and why.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    lookupMetadata: {
        parameters: {
            query: {
                /** @description Which provider's identifier `id` is: a provider's short name, or `imdb`. */
                source: string;
                /** @description The identifier. */
                id: string;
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
            /** @description The titles found, perhaps none */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Hits"];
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
            /**
             * @description `unavailable`: no provider that could answer could be asked, and nothing of theirs is in
             *     the cache: none has a key, their keys were refused, they asked to be left alone for now,
             *     or they cannot be reached. The message says which and why.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getMetadataMappings: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the media type, for example `series` */
                mediaType: string;
                /** @description Which provider's identifier `id` is, for example `tvdb`, `anidb` or `imdb` */
                source: string;
                /** @description The identifier */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The mappings, perhaps none */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MappingsAnswer"];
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
            /**
             * @description `unavailable`: no provider that could answer could be asked, and nothing of theirs is in
             *     the cache: none has a key, their keys were refused, they asked to be left alone for now,
             *     or they cannot be reached. The message says which and why.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    searchMetadata: {
        parameters: {
            query?: {
                /** @description The words to search for. */
                term?: string;
                /** @description Only titles of this year, where the provider can tell. */
                year?: number;
                /** @description `title` to search titles; `item` to search what is below them (albums, for music). */
                scope?: "title" | "item";
                /** @description For a search of albums: the artist they are by. */
                artist?: string;
                /** @description The most results wanted, 1 to 100; 10 when left out or 0. */
                limit?: number;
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
            /** @description The results, perhaps none */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Hits"];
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
            /**
             * @description `unavailable`: no provider that could answer could be asked, and nothing of theirs is in
             *     the cache: none has a key, their keys were refused, they asked to be left alone for now,
             *     or they cannot be reached. The message says which and why.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getMetadataTitle: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the media type, for example `movie` */
                mediaType: string;
                /** @description Which provider's identifier `id` is, for example `tmdb`, or `imdb` */
                source: string;
                /** @description The identifier */
                id: string;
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
                    "application/json": components["schemas"]["TitleAnswer"];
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
            /**
             * @description `unavailable`: no provider that could answer could be asked, and nothing of theirs is in
             *     the cache: none has a key, their keys were refused, they asked to be left alone for now,
             *     or they cannot be reached. The message says which and why.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    editMovies: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MovieEditorChange"];
            };
        };
        responses: {
            /** @description The movies as they are now */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Title"][];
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
    deleteMovies: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MovieEditorDelete"];
            };
        };
        responses: {
            /** @description The movies are gone */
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
    importExistingMovies: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MovieImportExisting"][];
            };
        };
        responses: {
            /** @description The movies added */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TitleDetail"][];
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
    movieImportCandidates: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the root folder */
                rootFolderId: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The folders */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MovieImportCandidate"][];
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
    deleteMovie: {
        parameters: {
            query?: {
                /** @description Delete the movie's folders too (into the recycle bin when one is set). */
                deleteFiles?: boolean;
                /** @description Keep import lists and collections from adding the movie again. */
                addImportExclusion?: boolean;
            };
            header?: never;
            path: {
                /** @description Id of the movie's title */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The movie is gone */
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
    refreshMovie: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the movie's title */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The movie as it is now */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Title"];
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
    getNaming: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The formats */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NamingConfig"];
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
    updateNaming: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NamingConfig"];
            };
        };
        responses: {
            /** @description The formats */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NamingConfig"];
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
    previewNaming: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NamingConfig"];
            };
        };
        responses: {
            /** @description Sample names */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NamingExamples"];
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
    namingTokens: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The tokens */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NamingToken"][];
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
    listNotifications: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The notifications */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NotificationView"][];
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
    createNotification: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NotificationInput"];
            };
        };
        responses: {
            /** @description The notification */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NotificationView"];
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
    runNotificationAction: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Name of the action, as the field names it */
                name: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NotificationActionInput"];
            };
        };
        responses: {
            /** @description What the action found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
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
    listNotificationKinds: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The kinds */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NotificationKind"][];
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
    testNotification: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NotificationInput"];
            };
        };
        responses: {
            /** @description What the test found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NotificationTestResult"];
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
    testAllNotifications: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description What each test found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NotificationTestResult"][];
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
    getNotification: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the notification */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The notification */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NotificationView"];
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
    updateNotification: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the notification */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NotificationInput"];
            };
        };
        responses: {
            /** @description The notification */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NotificationView"];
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
    deleteNotification: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the notification */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The notification is gone */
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
    testStoredNotification: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the notification */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NotificationInput"];
            };
        };
        responses: {
            /** @description What the test found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NotificationTestResult"];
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
    testSavedNotification: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the notification */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description What the test found */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NotificationTestResult"];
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
    listQualityDefinitions: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The definitions */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QualityDefinition"][];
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
    updateQualityDefinitions: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["QualityDefinitionInput"][];
            };
        };
        responses: {
            /** @description Every definition */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QualityDefinition"][];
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
    resetQualityDefinitions: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Every definition */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QualityDefinition"][];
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
    listQualityProfiles: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The profiles */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QualityProfile"][];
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
    createQualityProfile: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["QualityProfileInput"];
            };
        };
        responses: {
            /** @description The new profile */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QualityProfile"];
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
    qualityProfileSchema: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The template */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QualityProfile"];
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
    getQualityProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The profile */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QualityProfile"];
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
    updateQualityProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["QualityProfileInput"];
            };
        };
        responses: {
            /** @description The changed profile */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QualityProfile"];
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
    deleteQualityProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted */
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
    listQueue: {
        parameters: {
            query?: {
                /** @description Page to return, counted from 1. */
                page?: number;
                /** @description Entries per page, at most 1000. */
                pageSize?: number;
                /** @description Only downloads for titles of this media type. */
                mediaType?: string;
                /** @description Also downloads in Mediarr's categories that Mediarr did not grab. */
                includeUnknown?: boolean;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description One page of the queue */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_QueueItem"];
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
    refreshQueue: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The command that does it */
            201: {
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
    getQueueStatus: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The counts */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QueueSummary"];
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
    removeFromQueue: {
        parameters: {
            query?: {
                /** @description Remove the download and its files from the client. */
                removeFromClient?: boolean;
                /** @description Do not grab this release again; search for another one unless `skipRedownload`. */
                blocklist?: boolean;
                /** @description When blocklisting: do not search for another release. */
                skipRedownload?: boolean;
                /**
                 * @description When not removing from the client: move it to the post-import category instead, so
                 *     that it is no longer in Mediarr's.
                 */
                changeCategory?: boolean;
            };
            header?: never;
            path: {
                /** @description Id of the entry */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The entry is gone */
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
            /** @description `safe_mode`: safe mode is on, and this would change something in a download client. */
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
            /**
             * @description `unavailable`: the download client, or the indexer the release is on, could not be
             *     reached, refused the credentials or answered with an error. The message says which.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    retryQueueItem: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the entry */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The entry as it is now */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QueueItem"];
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
            /**
             * @description `unavailable`: the download client, or the indexer the release is on, could not be
             *     reached, refused the credentials or answered with an error. The message says which.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    releaseCatalog: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The catalog */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ReleaseCatalog"];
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
    grabFoundRelease: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ReleaseGrabInput"];
            };
        };
        responses: {
            /** @description The grab */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["GrabResult"];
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
            /** @description `safe_mode`: safe mode is on, and this would change something in a download client. */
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
            /**
             * @description `unavailable`: the download client, or the indexer the release is on, could not be
             *     reached, refused the credentials or answered with an error. The message says which.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    releaseMediaTypes: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The media types */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ReleaseMediaType"][];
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
    parseRelease: {
        parameters: {
            query: {
                /** @description The media type whose rules read the title, for example `movie`. */
                mediaType: string;
                /** @description The release title, at most 1000 characters. */
                title: string;
                /**
                 * @description Score the matching custom formats with this quality profile; the media type's first
                 *     profile when left out.
                 */
                profileId?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description What the title says */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ParseResult"];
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
    searchReleases: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ReleaseSearchRequest"];
            };
        };
        responses: {
            /** @description The releases found, best first */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SearchedRelease"][];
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
    searchAndGrab: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ReleaseSearchRequest"];
            };
        };
        responses: {
            /** @description What the search did */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomaticSearchResult"];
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
    listReleaseProfiles: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The profiles */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ReleaseProfile"][];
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
    createReleaseProfile: {
        parameters: {
            query: {
                /** @description The media type, for example `movie`. */
                mediaType: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ReleaseProfileInput"];
            };
        };
        responses: {
            /** @description The new profile */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ReleaseProfile"];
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
    getReleaseProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The profile */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ReleaseProfile"];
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
    updateReleaseProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ReleaseProfileInput"];
            };
        };
        responses: {
            /** @description The changed profile */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ReleaseProfile"];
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
    deleteReleaseProfile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the profile */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted */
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
    listRemotePathMappings: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The mappings */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RemotePathMapping"][];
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
    createRemotePathMapping: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["RemotePathMappingInput"];
            };
        };
        responses: {
            /** @description The mapping */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RemotePathMapping"];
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
    getRemotePathMapping: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the mapping */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The mapping */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RemotePathMapping"];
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
    updateRemotePathMapping: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the mapping */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["RemotePathMappingInput"];
            };
        };
        responses: {
            /** @description The mapping */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RemotePathMapping"];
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
    deleteRemotePathMapping: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the mapping */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The mapping is gone */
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
    search: {
        parameters: {
            query?: {
                query?: string;
                /** @description `search`, `tvsearch`, `movie`, `music` or `book`. */
                type?: string;
                /** @description Indexer ids, separated by commas; none searches every enabled indexer. */
                indexerIds?: string;
                /** @description Category ids, separated by commas. */
                categories?: string;
                limit?: number;
                offset?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Releases and how each indexer did */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SearchResults"];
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
    searchWith: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SearchRequest"];
            };
        };
        responses: {
            /** @description Releases and how each indexer did */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SearchResults"];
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
    grabSearchRelease: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SearchGrab"];
            };
        };
        responses: {
            /** @description The grab */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["GrabResult"];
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
            /** @description `safe_mode`: safe mode is on, and this would change something in a download client. */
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
            /**
             * @description `unavailable`: the download client, or the indexer the release is on, could not be
             *     reached, refused the credentials or answered with an error. The message says which.
             */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    grabSearchReleases: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SearchGrabBulk"];
            };
        };
        responses: {
            /** @description What became of each */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SearchGrabOutcome"][];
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
    titleStats: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the media type */
                mediaType: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The statistics, one entry per title with files */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TitleStats"][];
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
    addTitleFromSource: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AddFromSource"];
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
    listTitleFiles: {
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
            /** @description The files */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaFile"][];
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
    previewRename: {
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
            /** @description The files whose name would change */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RenamePreview"][];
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
    renameFiles: {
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
                "application/json": components["schemas"]["RenameInput"];
            };
        };
        responses: {
            /** @description How many files were renamed */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "text/plain": number;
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
    rescanTitle: {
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
            /** @description What was found, by version */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ScanResult"][];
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
    wantedCutoffUnmet: {
        parameters: {
            query?: {
                page?: number;
                pageSize?: number;
                mediaType?: string;
                /** @description Only monitored ones (the default), or only unmonitored ones. */
                monitored?: boolean;
                /** @description `title` or `releaseDate`. */
                sortKey?: string;
                ascending?: boolean;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description One page */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_WantedEntry"];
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
    wantedMissing: {
        parameters: {
            query?: {
                page?: number;
                pageSize?: number;
                mediaType?: string;
                /** @description Only monitored ones (the default), or only unmonitored ones. */
                monitored?: boolean;
                /** @description `title` or `releaseDate`. */
                sortKey?: string;
                ascending?: boolean;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description One page */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_WantedEntry"];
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
}
