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
        /** @description A category: a standard one, or one of an indexer's own (id 100000 and above). */
        Category: {
            /** Format: int32 */
            id: number;
            name: string;
            description?: string | null;
            subCategories?: components["schemas"]["Category"][];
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
        HealthIssue: {
            /** @description Name of the check that reported it. */
            source: string;
            level: components["schemas"]["Level"];
            message: string;
        };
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
        Ids: {
            ids: number[];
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
        /**
         * @description Who can use an indexer.
         * @enum {string}
         */
        Privacy: "public" | "semiPrivate" | "private";
        /**
         * @description How a release is downloaded.
         * @enum {string}
         */
        Protocol: "torrent" | "usenet";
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
        /** @description A release found on an indexer. */
        Release: {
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
        /** @description A release found by a search, with the indexer that found it. */
        ReleaseResource: components["schemas"]["Release"] & {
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
        /** @description The outcome of testing one saved indexer. */
        TestOutcome: components["schemas"]["TestResult"] & {
            /** Format: int64 */
            id: number;
        };
        /** @description The outcome of a test. */
        TestResult: {
            ok: boolean;
            message: string;
            problems?: components["schemas"]["FieldProblem"][];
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
