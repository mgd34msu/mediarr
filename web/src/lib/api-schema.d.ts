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
    "/auth/login/emby": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Signs in with an account of the Emby server set up here. */
        post: operations["loginEmby"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/auth/login/jellyfin": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Signs in with an account of the Jellyfin server set up here. */
        post: operations["loginJellyfin"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/auth/login/local": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Signs in with a user name (or email) and password. */
        post: operations["loginLocal"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/auth/login/plex": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Finishes signing in with Plex once the visitor signed in at plex.tv. `202` while they have
         *     not yet: ask again.
         */
        post: operations["loginPlex"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/auth/logout": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Signs out: the session ends and the cookie is removed. */
        post: operations["logout"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/auth/me": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The signed-in user. */
        get: operations["getAuthMe"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/auth/plex/pin": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Starts signing in with Plex: a PIN, and the plex.tv address to send the visitor to. */
        post: operations["createPlexPin"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/auth/setup": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Makes the owner on first run, with a password, and signs them in. */
        post: operations["setupOwner"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/auth/status": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** What the sign-in page needs: whether an owner is to be set up, and the ways to sign in. */
        get: operations["getAuthStatus"];
        put?: never;
        post?: never;
        delete?: never;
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
    "/discover/catalog/{catalog}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The choices of a catalog: genres, languages, regions, certifications, streaming services. */
        get: operations["discoverCatalog"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/collection/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** A collection of films, with the marks of each. */
        get: operations["discoverCollection"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/company/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** A studio or a network. */
        get: operations["discoverCompany"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/keyword/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** A keyword. */
        get: operations["discoverKeyword"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/list": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** A list to browse, with the marks of what is requested and available. */
        get: operations["discoverList"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/music": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Artists found by name, for requesting music. */
        get: operations["discoverMusic"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/named": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Keywords or studios whose names match words, for making Discover rows. */
        get: operations["discoverNamed"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/person/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** A person with what they were in. */
        get: operations["discoverPerson"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/recent": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** What was added to the media servers lately. */
        get: operations["discoverRecentlyAdded"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/slider": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The rows of the Discover page, in order. */
        get: operations["listDiscoverSliders"];
        put?: never;
        /** Adds a row to the Discover page. */
        post: operations["createDiscoverSlider"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/slider/order": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Puts the rows of the Discover page in a new order and turns them on or off. */
        put: operations["orderDiscoverSliders"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/slider/reset": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Puts the Discover page back as it was at first. */
        post: operations["resetDiscoverSliders"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/slider/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Changes a row of the Discover page. */
        put: operations["updateDiscoverSlider"];
        post?: never;
        /** Removes a row of the Discover page. */
        delete: operations["deleteDiscoverSlider"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/title/{mediaType}/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Everything the request page of a title shows: the title in full, what is requested and
         *     available of it, where the media servers have it.
         */
        get: operations["discoverTitle"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/discover/watchlist/{userId}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** A user's watchlist: one's own, or another's with the permission to see watchlists. */
        get: operations["discoverWatchlist"];
        put?: never;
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
    "/issue": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One page of issues: the signed-in user's own, or everyone's for those who may see them. */
        get: operations["listIssues"];
        put?: never;
        /** Reports a problem with a title that is available. */
        post: operations["createIssue"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/issue/comment/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Changes one's own comment. */
        put: operations["updateIssueComment"];
        post?: never;
        /** Removes a comment. */
        delete: operations["deleteIssueComment"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/issue/count": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** How many issues there are by status and kind. */
        get: operations["countIssues"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/issue/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One issue with its comments. */
        get: operations["getIssue"];
        put?: never;
        post?: never;
        /** Removes an issue with its comments. */
        delete: operations["deleteIssue"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/issue/{id}/comment": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Adds a comment to an issue. */
        post: operations["commentIssue"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/issue/{id}/status": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Resolves or reopens an issue. */
        put: operations["setIssueStatus"];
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
    "/me/apikey": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The signed-in user's API keys; the keys themselves are not shown again. */
        get: operations["listMyApiKeys"];
        put?: never;
        /** Makes an API key for the signed-in user. The key is in this answer only. */
        post: operations["createMyApiKey"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/me/apikey/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** Removes one of the signed-in user's API keys. */
        delete: operations["deleteMyApiKey"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/me/password": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Changes the signed-in user's password. Their other sessions end. */
        put: operations["changeMyPassword"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/me/profile": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The signed-in user with their settings and quotas. */
        get: operations["getMyProfile"];
        /** Changes the signed-in user's name, email and settings. */
        put: operations["updateMyProfile"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/me/session": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The signed-in user's sessions. */
        get: operations["listMySessions"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/me/session/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** Ends one of the signed-in user's sessions. */
        delete: operations["revokeMySession"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/me/watchlist": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The signed-in user's watchlist. */
        get: operations["listMyWatchlist"];
        put?: never;
        /** Puts a title on the signed-in user's watchlist. */
        post: operations["addToMyWatchlist"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/me/watchlist/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** Takes a title off the signed-in user's watchlist. */
        delete: operations["removeFromMyWatchlist"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/mediaserver": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every media server, tokens never shown. */
        get: operations["listMediaServers"];
        put?: never;
        /**
         * Adds a media server. It is asked about itself and its libraries at once; a server that
         *     cannot be reached is still saved, with the error.
         */
        post: operations["createMediaServer"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/mediaserver/plex/devices": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The Plex servers the caller's Plex account can reach, to pick one from. */
        get: operations["listPlexDevices"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/mediaserver/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Tries a media server before it is saved: who it is and which libraries it has. For a
         *     saved server, name it to use its saved token when none is given.
         */
        post: operations["testNewMediaServer"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/mediaserver/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One media server. */
        get: operations["getMediaServer"];
        /** Changes a media server. A token left out keeps the saved one. */
        put: operations["updateMediaServer"];
        post?: never;
        /** Removes a media server with what was synced from it. */
        delete: operations["deleteMediaServer"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/mediaserver/{id}/accounts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The accounts of a server: Jellyfin's and Emby's users, or the Plex owner's friends. */
        get: operations["listMediaServerAccounts"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/mediaserver/{id}/library/refresh": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Reads the server's libraries again. */
        post: operations["refreshMediaServerLibraries"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/mediaserver/{id}/library/{libraryId}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Turns syncing of one library on or off. */
        put: operations["setMediaServerLibrary"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/mediaserver/{id}/library/{libraryId}/scan": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Asks the server to scan one of its libraries. Refused in safe mode. */
        post: operations["scanMediaServerLibrary"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/mediaserver/{id}/sync": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Starts a sync of one server: the command is queued and its progress shows with the
         *     other commands.
         */
        post: operations["syncMediaServer"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/mediaserver/{id}/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tries a saved media server. */
        post: operations["testMediaServer"];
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
    "/request": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One page of requests: the signed-in user's own, or everyone's for those who may see them. */
        get: operations["listMediaRequests"];
        put?: never;
        /**
         * Requests a title, some seasons of a series or some albums of an artist. It is approved at
         *     once when the requester's permissions or a rule say so.
         */
        post: operations["createMediaRequest"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/request/blocklist": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The titles that cannot be requested. */
        get: operations["listMediaRequestBlocklist"];
        put?: never;
        /** Puts a title on the request blocklist. */
        post: operations["blockMediaRequestTitle"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/request/blocklist/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** Takes a title off the request blocklist. */
        delete: operations["unblockMediaRequestTitle"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/request/count": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** How many requests there are by status. */
        get: operations["countMediaRequests"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/request/rule": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The rules that give requests a profile, root folder, tags or approval. */
        get: operations["listMediaRequestRules"];
        put?: never;
        /** Adds a request rule. */
        post: operations["createMediaRequestRule"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/request/rule/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Changes a request rule. */
        put: operations["updateMediaRequestRule"];
        post?: never;
        /** Removes a request rule. */
        delete: operations["deleteMediaRequestRule"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/request/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One request. */
        get: operations["getMediaRequest"];
        /** Changes a pending request. */
        put: operations["updateMediaRequest"];
        post?: never;
        /** Removes a request. What was added to the library stays there. */
        delete: operations["deleteMediaRequest"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/request/{id}/approve": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Approves a request: the title goes into the library as the version asked for, with the
         *     profile, root folder and tags given here or worked out, and is searched for.
         */
        post: operations["approveMediaRequest"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/request/{id}/decline": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Declines a pending request, with why. */
        post: operations["declineMediaRequest"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/request/{id}/retry": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Tries a failed request again. */
        post: operations["retryMediaRequest"];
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
    "/user": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One page of users. */
        get: operations["listUsers"];
        put?: never;
        /** Adds a local user. */
        post: operations["createUser"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/user/bulk": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** Gives several users the same permissions. The owner and the changer are left as they are. */
        put: operations["updateUsersBulk"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/user/import": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Makes users of accounts of a media server. */
        post: operations["importUsers"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/user/import/{serverId}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The accounts of a media server, with the users they already are. */
        get: operations["listUserImportCandidates"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/user/permissions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Every permission, with its value, as the user form offers them. */
        get: operations["listUserPermissions"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/user/roles": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The roles offered when a user is edited: named sets of permissions. */
        get: operations["listUserRoles"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/user/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One user with their settings and quotas. */
        get: operations["getUser"];
        /** Changes a user. Only permissions the changer holds can be given. */
        put: operations["updateUser"];
        post?: never;
        /** Removes a user. Their requests and issues stay. */
        delete: operations["deleteUser"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/user/{id}/session": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** Ends every session of a user. */
        delete: operations["revokeUserSessions"];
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
        AuthLocalLogin: {
            /** @description The user name or email. */
            username: string;
            password: string;
            /** @description Keep the session for the configured number of days rather than until the browser closes. */
            remember?: boolean;
        };
        /** @description The signed-in user with what they may do. */
        AuthMe: {
            user: components["schemas"]["UserView"];
            preferences: components["schemas"]["UserPreferences"];
            /**
             * @description How this visitor is signed in: `session`, `apiKey`, `basic`, `external`, `none`,
             *     `local`.
             */
            via: string;
        };
        AuthMediaServerLogin: {
            username: string;
            password?: string;
            remember?: boolean;
        };
        /**
         * @description How the web interface and the API are protected.
         * @enum {string}
         */
        AuthMethod: "none" | "basic" | "forms" | "external";
        AuthPlexLogin: {
            /** Format: int64 */
            pinId: number;
            remember?: boolean;
        };
        /** @description A Plex PIN to send the visitor to plex.tv with. */
        AuthPlexPin: {
            /** Format: int64 */
            id: number;
            code: string;
            /** @description Where the visitor signs in to Plex. */
            authUrl: string;
        };
        /**
         * @description Whether addresses on the local network skip signing in.
         * @enum {string}
         */
        AuthRequired: "enabled" | "disabledForLocalAddresses";
        /** @description A signed-in browser. */
        AuthSessionView: {
            /** @description The first characters of the session's hash, to name it. */
            id: string;
            method: string;
            userAgent: string | null;
            address: string | null;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            lastSeenAt: string;
            /** Format: date-time */
            expiresAt: string;
            /** @description The session of this browser. */
            current: boolean;
        };
        /** @description Sign-in: the method, who may sign in how, and what a new user starts with. */
        AuthSettings: {
            /** @default forms */
            method: components["schemas"]["AuthMethod"];
            /** @default enabled */
            required: components["schemas"]["AuthRequired"];
            /**
             * @description Addresses (or networks, `10.0.0.0/8`) of the proxies whose forwarded headers are
             *     believed: the client address, the scheme, and with the external method the user.
             * @default []
             */
            trustedProxies: string[];
            /**
             * @description The header a trusted proxy names the signed-in user in, with the external method.
             * @default Remote-User
             */
            externalUserHeader: string;
            /**
             * @description Whether a user the proxy names that is not known yet is made, with the default
             *     permissions.
             * @default false
             */
            externalCreateUsers: boolean;
            /**
             * @description Sign in with a user name (or email) and password kept here.
             * @default true
             */
            localLogin: boolean;
            /**
             * @description Sign in with a Plex account that can reach the Plex server set up here.
             * @default true
             */
            plexLogin: boolean;
            /**
             * @description Sign in with an account of the Jellyfin server set up here.
             * @default true
             */
            jellyfinLogin: boolean;
            /**
             * @description Sign in with an account of the Emby server set up here.
             * @default true
             */
            embyLogin: boolean;
            /**
             * @description Whether someone signing in with a media server account not imported yet becomes a
             *     user. Off, only imported users can sign in that way.
             * @default true
             */
            newMediaServerUsers: boolean;
            /**
             * Format: int32
             * @description How long a session lasts without being used, in days.
             * @default 30
             */
            sessionDays: number;
            /**
             * Format: int64
             * @description The permissions a new user starts with.
             * @default 6291488
             */
            defaultPermissions: number;
        };
        /** @description The owner, made on first run. */
        AuthSetup: {
            username: string;
            password: string;
            email?: string | null;
        };
        /** @description What the sign-in page needs to know before anyone is signed in. */
        AuthStatus: {
            /** @description No user exists yet: the owner is to be made. */
            setupRequired: boolean;
            method: components["schemas"]["AuthMethod"];
            localLogin: boolean;
            /** @description Plex sign-in is on and a Plex server is set up. */
            plexLogin: boolean;
            /** @description Jellyfin sign-in is on; the server's name when one is set up. */
            jellyfinServer: string | null;
            embyServer: string | null;
            /** @description Whether this visitor is signed in. */
            signedIn: boolean;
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
        Capability: "search" | "lookup" | "details" | "credits" | "artwork" | "crossReferences" | "sceneMappings" | "animeMappings" | "discovery";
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
        /** @description A collection of films with the marks of each. */
        DiscoverCollection: {
            ids: {
                [key: string]: string;
            };
            name: string;
            overview: string | null;
            images: components["schemas"]["Image"][];
            parts: components["schemas"]["DiscoverEntry"][];
        };
        /** @description A studio or a network. */
        DiscoverCompany: {
            /** Format: int64 */
            id: number;
            name: string;
            description: string | null;
            headquarters: string | null;
            homepage: string | null;
            originCountry: string | null;
            images: components["schemas"]["Image"][];
        };
        /** @description A title on Discover with its marks. */
        DiscoverEntry: components["schemas"]["DiscoverHit"] & {
            status: components["schemas"]["DiscoverMediaStatus"];
        };
        /** @description One entry of a discovery list. */
        DiscoverHit: {
            media: components["schemas"]["DiscoverMedia"];
            /** @description The provider that gave the result. */
            source: string;
            ids: components["schemas"]["BTreeMap"];
            title: string;
            originalTitle: string | null;
            originalLanguage: string | null;
            /** Format: int32 */
            year: number | null;
            /** @description First release or first air date. */
            date: string | null;
            overview: string | null;
            genreIds: number[];
            /**
             * Format: double
             * @description Average rating from 0 to 10.
             */
            voteAverage: number | null;
            /** Format: int64 */
            voteCount: number | null;
            /** Format: double */
            popularity: number | null;
            images: components["schemas"]["Image"][];
            /** @description For a person: the department they are known for. */
            knownForDepartment: string | null;
            /** @description For a person: the titles they are known for. */
            knownFor: components["schemas"]["DiscoverHit"][];
        };
        /** @description A keyword titles are tagged with. */
        DiscoverKeyword: {
            /** Format: int64 */
            id: number;
            name: string;
        };
        /**
         * @description What a result of a discovery list is.
         * @enum {string}
         */
        DiscoverMedia: "movie" | "series" | "person" | "collection" | "artist";
        /** @description The marks a title carries on Discover. */
        DiscoverMediaStatus: {
            availability: components["schemas"]["MediaAvailability"];
            availability4k: components["schemas"]["MediaAvailability"];
            /**
             * Format: int64
             * @description The library title, when it is in the library.
             */
            titleId: number | null;
            /** @description The media type it would be requested as. */
            mediaType: string | null;
        };
        /** @description Keywords or studios found by name. */
        DiscoverNamed: {
            results: components["schemas"]["DiscoverOption"][];
            /** Format: int32 */
            totalPages: number;
        };
        /** @description A genre, a language, a region or another named choice of the provider. */
        DiscoverOption: {
            /** @description The provider's id or code. */
            id: string;
            name: string;
            /** @description The name in English, where it differs. */
            englishName: string | null;
            /** @description Pictures that stand for it, such as backdrops of titles of a genre or a logo. */
            images: components["schemas"]["Image"][];
        };
        /** @description How much of a season or an album there is. */
        DiscoverPartStatus: {
            /**
             * Format: int32
             * @description The season number, for a series.
             */
            number: number | null;
            /** @description The album's MusicBrainz id, for an artist. */
            foreignId: string | null;
            availability: components["schemas"]["MediaAvailability"];
            availability4k: components["schemas"]["MediaAvailability"];
        };
        /** @description What was added to the media servers lately, matched to what can be requested. */
        DiscoverRecent: {
            mediaType: string;
            source: string;
            foreignId: string;
            title: string;
            /** Format: int32 */
            year: number | null;
            /** Format: date-time */
            addedAt: string;
            serverName: string;
        };
        /** @description A page of Discover. */
        DiscoverResults: {
            /** Format: int32 */
            page: number;
            /** Format: int32 */
            totalPages: number;
            /** Format: int64 */
            totalResults: number;
            results: components["schemas"]["DiscoverEntry"][];
            /** @description Whether some of it came from the cache because a provider could not be reached. */
            stale: boolean;
        };
        DiscoverSlider: {
            /** Format: int64 */
            id: number;
            kind: components["schemas"]["DiscoverSliderKind"];
            builtin: boolean;
            enabled: boolean;
            /** Format: int32 */
            position: number;
            title: string | null;
            data: string | null;
        };
        DiscoverSliderInput: {
            kind: components["schemas"]["DiscoverSliderKind"];
            title: string;
            data: string;
            enabled?: boolean;
        };
        /**
         * @description What a row of the Discover page shows.
         * @enum {string}
         */
        DiscoverSliderKind: "recentlyAdded" | "recentRequests" | "plexWatchlist" | "trending" | "popularMovies" | "movieGenres" | "upcomingMovies" | "studios" | "popularSeries" | "seriesGenres" | "upcomingSeries" | "networks" | "movieKeyword" | "seriesKeyword" | "movieGenre" | "seriesGenre" | "studio" | "network" | "search" | "movieStreaming" | "seriesStreaming";
        /** @description The rows in their new order, with whether each is shown. */
        DiscoverSliderOrder: {
            sliders: components["schemas"]["DiscoverSliderPlace"][];
        };
        DiscoverSliderPlace: {
            /** Format: int64 */
            id: number;
            enabled: boolean;
        };
        /** @description One title in full, with everything a request page shows. */
        DiscoverTitle: {
            mediaType: string;
            source: string;
            foreignId: string;
            movie: components["schemas"]["Movie"] | null;
            series: components["schemas"]["Series"] | null;
            artist: components["schemas"]["Artist"] | null;
            status: components["schemas"]["DiscoverMediaStatus"];
            parts: components["schemas"]["DiscoverPartStatus"][];
            /** @description The requests of the title that the visitor may see. */
            requests: components["schemas"]["MediaRequestView"][];
            /** @description Where the media servers have it. */
            presence: components["schemas"]["MediaServerPresence"][];
            /** Format: int64 */
            openIssues: number;
            blocklisted: boolean;
            /** @description The version names a request can go to: the standard one and, when allowed, 4K. */
            versionName: string;
            fourKVersionName: string | null;
            stale: boolean;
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
        /** @description A library as the server lists it. */
        FoundLibrary: {
            key: string;
            name: string;
            kind: components["schemas"]["MediaServerLibraryKind"];
            locations: string[];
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
        IssueCommentInput: {
            message: string;
        };
        IssueCommentView: {
            /** Format: int64 */
            id: number;
            user: components["schemas"]["UserBrief"];
            message: string;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
        };
        IssueCounts: {
            /** Format: int64 */
            total: number;
            /** Format: int64 */
            open: number;
            /** Format: int64 */
            resolved: number;
            /** Format: int64 */
            video: number;
            /** Format: int64 */
            audio: number;
            /** Format: int64 */
            subtitles: number;
            /** Format: int64 */
            other: number;
        };
        IssueInput: {
            mediaType: string;
            source?: string | null;
            foreignId: string;
            kind: components["schemas"]["IssueKind"];
            /** Format: int32 */
            season?: number | null;
            /** Format: int32 */
            episode?: number | null;
            is4k?: boolean;
            /** @description What is wrong. */
            message: string;
        };
        /** @enum {string} */
        IssueKind: "video" | "audio" | "subtitles" | "other";
        IssuePage: {
            /** Format: int64 */
            page: number;
            /** Format: int64 */
            pageSize: number;
            /** Format: int64 */
            total: number;
            records: components["schemas"]["IssueView"][];
        };
        /** @enum {string} */
        IssueStatus: "open" | "resolved";
        /** @description What an issue's status is changed to. */
        IssueStatusChange: {
            status: components["schemas"]["IssueStatus"];
        };
        IssueView: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            source: string;
            foreignId: string;
            title: string;
            poster: string | null;
            kind: components["schemas"]["IssueKind"];
            status: components["schemas"]["IssueStatus"];
            /**
             * Format: int32
             * @description The season, for a series; null for the whole series.
             */
            season: number | null;
            /** Format: int32 */
            episode: number | null;
            is4k: boolean;
            createdBy: components["schemas"]["UserBrief"];
            modifiedBy: components["schemas"]["UserBrief"] | null;
            comments: components["schemas"]["IssueCommentView"][];
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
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
        /**
         * @description How much of a title there is, as the marks on Discover show it.
         * @enum {string}
         */
        MediaAvailability: "unknown" | "pending" | "processing" | "partiallyAvailable" | "available" | "blocklisted";
        /**
         * @description What a release holds: a film, episodes of a series, or music.
         * @enum {string}
         */
        MediaReleaseKind: "movie" | "episode" | "music";
        /** @description Approving a request, choosing what it gets. */
        MediaRequestApproval: {
            /**
             * Format: int64
             * @default null
             */
            profileId: number | null;
            /**
             * Format: int64
             * @default null
             */
            rootFolderId: number | null;
            /** @default null */
            tags: number[] | null;
        };
        /** @description A title that cannot be requested. */
        MediaRequestBlock: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            source: string;
            foreignId: string;
            title: string;
            user: components["schemas"]["UserBrief"] | null;
            reason: string | null;
            /** Format: date-time */
            createdAt: string;
        };
        MediaRequestBlockInput: {
            mediaType: string;
            source?: string | null;
            foreignId: string;
            title: string;
            reason?: string | null;
        };
        /** @description A change to a request. Fields left out stay. */
        MediaRequestChange: {
            /** @default null */
            is4k: boolean | null;
            /** @default null */
            seasons: number[] | null;
            /** @default null */
            albums: string[] | null;
            /**
             * Format: int64
             * @default null
             */
            userId: number | null;
            /**
             * Format: int64
             * @default null
             */
            profileId: number | null;
            /**
             * Format: int64
             * @default null
             */
            rootFolderId: number | null;
            /** @default null */
            tags: number[] | null;
        };
        MediaRequestCounts: {
            /** Format: int64 */
            total: number;
            /** Format: int64 */
            pending: number;
            /** Format: int64 */
            approved: number;
            /** Format: int64 */
            processing: number;
            /** Format: int64 */
            available: number;
            /** Format: int64 */
            declined: number;
            /** Format: int64 */
            failed: number;
            /** @description By media type. */
            byMediaType: {
                [key: string]: number;
            };
        };
        /** @description Declining a request, with why. */
        MediaRequestDecline: {
            /** @default null */
            reason: string | null;
        };
        /**
         * @description What a request of one media type gets unless the user, a rule or an approver says
         *     otherwise.
         */
        MediaRequestDefaults: {
            /**
             * @description Whether this media type can be requested.
             * @default false
             */
            enabled: boolean;
            /**
             * @description The version the standard request goes to.
             * @default
             */
            versionName: string;
            /**
             * Format: int64
             * @default null
             */
            rootFolderId: number | null;
            /**
             * Format: int64
             * @description The quality profile, by id, of the version made for the request.
             * @default null
             */
            profileId: number | null;
            /** @default [] */
            tags: number[];
            /**
             * @description Whether a 4K version can be requested.
             * @default false
             */
            fourKEnabled: boolean;
            /**
             * @description The version a 4K request goes to.
             * @default
             */
            fourKVersionName: string;
            /**
             * Format: int64
             * @default null
             */
            fourKRootFolderId: number | null;
            /**
             * Format: int64
             * @default null
             */
            fourKProfileId: number | null;
            /** @default [] */
            fourKTags: number[];
            /**
             * @description Whether the new title is searched for once it is approved.
             * @default false
             */
            searchOnApprove: boolean;
            /**
             * @description How many of these one user may request, unless the user has their own limit.
             * @default {
             *       "days": 0,
             *       "limit": 0
             *     }
             */
            quota: components["schemas"]["UserQuotaLimit"];
        };
        /** @description A new request. */
        MediaRequestInput: {
            /** @description The media type (`movie`, `series`, `artist`). */
            mediaType: string;
            /**
             * @description The provider of the foreign id; `tmdb` when left out for films and series,
             *     `musicbrainz` for music.
             */
            source?: string | null;
            foreignId: string;
            /** @description Request the 4K version. */
            is4k?: boolean;
            /** @description For a series: the season numbers. Left out or empty: every season. */
            seasons?: number[];
            /** @description For an artist: the albums' MusicBrainz ids. Left out or empty: the artist whole. */
            albums?: string[];
            /**
             * Format: int64
             * @description Who the request is for; for those who manage requests.
             */
            userId?: number | null;
            /**
             * Format: int64
             * @description Advanced: the quality profile.
             */
            profileId?: number | null;
            /**
             * Format: int64
             * @description Advanced: the root folder.
             */
            rootFolderId?: number | null;
            /** @description Advanced: tags. */
            tags?: number[] | null;
        };
        /** @description A season of a series or an album of an artist in a request. */
        MediaRequestItemView: {
            /** Format: int64 */
            id: number;
            /** @description `season` or `album`. */
            kind: string;
            /** Format: int32 */
            number: number | null;
            foreignId: string | null;
            name: string;
            status: components["schemas"]["MediaRequestStatus"];
        };
        MediaRequestPage: {
            /** Format: int64 */
            page: number;
            /** Format: int64 */
            pageSize: number;
            /** Format: int64 */
            total: number;
            records: components["schemas"]["MediaRequestView"][];
        };
        /** @description A rule giving matching requests a profile, root folder, tags or approval. */
        MediaRequestRule: {
            /** Format: int64 */
            id: number;
            name: string;
            mediaType: string;
            /** @description Only requests for this version; null for every version. */
            versionName: string | null;
            /** @description Only requests of these users; empty for everyone. */
            users: number[];
            /** @description Only titles with one of these genres (by name, without regard to case). */
            genres: string[];
            /** @description Only titles made in one of these languages (ISO 639). */
            languages: string[];
            /** @description Only titles with one of these keywords. */
            keywords: string[];
            /** Format: int64 */
            profileId: number | null;
            /** Format: int64 */
            rootFolderId: number | null;
            tags: number[];
            /** @description Whether matching requests are approved at once. */
            autoApprove: boolean;
        };
        MediaRequestRuleInput: {
            name: string;
            mediaType: string;
            versionName?: string | null;
            users?: number[];
            genres?: string[];
            languages?: string[];
            keywords?: string[];
            /** Format: int64 */
            profileId?: number | null;
            /** Format: int64 */
            rootFolderId?: number | null;
            tags?: number[];
            autoApprove?: boolean;
        };
        /** @description Requests: what each media type gets, and how the flow behaves. */
        MediaRequestSettings: {
            /**
             * @description By media type id (`movie`, `series`, `artist`).
             * @default {
             *       "artist": {
             *         "enabled": true,
             *         "fourKEnabled": false,
             *         "fourKProfileId": null,
             *         "fourKRootFolderId": null,
             *         "fourKTags": [],
             *         "fourKVersionName": "4K",
             *         "profileId": null,
             *         "quota": {
             *           "days": 0,
             *           "limit": 0
             *         },
             *         "rootFolderId": null,
             *         "searchOnApprove": true,
             *         "tags": [],
             *         "versionName": "Standard"
             *       },
             *       "movie": {
             *         "enabled": true,
             *         "fourKEnabled": true,
             *         "fourKProfileId": null,
             *         "fourKRootFolderId": null,
             *         "fourKTags": [],
             *         "fourKVersionName": "4K",
             *         "profileId": null,
             *         "quota": {
             *           "days": 0,
             *           "limit": 0
             *         },
             *         "rootFolderId": null,
             *         "searchOnApprove": true,
             *         "tags": [],
             *         "versionName": "Standard"
             *       },
             *       "series": {
             *         "enabled": true,
             *         "fourKEnabled": true,
             *         "fourKProfileId": null,
             *         "fourKRootFolderId": null,
             *         "fourKTags": [],
             *         "fourKVersionName": "4K",
             *         "profileId": null,
             *         "quota": {
             *           "days": 0,
             *           "limit": 0
             *         },
             *         "rootFolderId": null,
             *         "searchOnApprove": true,
             *         "tags": [],
             *         "versionName": "Standard"
             *       }
             *     }
             */
            media: {
                [key: string]: components["schemas"]["MediaRequestDefaults"];
            };
            /**
             * @description Whether a series request takes only the seasons asked for (otherwise every season).
             * @default true
             */
            partialRequests: boolean;
            /**
             * @description Whether specials (season 0) can be requested.
             * @default false
             */
            allowSpecials: boolean;
            /**
             * @description Whether what is already available is hidden from Discover.
             * @default false
             */
            hideAvailable: boolean;
            /**
             * @description Whether titles on the blocklist are hidden from Discover.
             * @default true
             */
            hideBlocklisted: boolean;
            /**
             * @description The region Discover asks for (ISO 3166), empty for the provider's own.
             * @default
             */
            discoverRegion: string;
            /**
             * @description The language Discover lists in (ISO 639), empty for the metadata language.
             * @default
             */
            discoverLanguage: string;
            /**
             * @description The language films and series were made in to list by default; empty for all.
             * @default
             */
            originalLanguage: string;
            /**
             * Format: int32
             * @description Days after which a request that is available, declined or failed is removed; 0 keeps
             *     them.
             * @default 0
             */
            cleanupDays: number;
        };
        /**
         * @description Where a request stands.
         * @enum {string}
         */
        MediaRequestStatus: "pending" | "approved" | "declined" | "failed" | "partiallyAvailable" | "available";
        /** @description A request. */
        MediaRequestView: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            /** @description The provider the foreign id is of (`tmdb`, `tvdb`, `musicbrainz`). */
            source: string;
            foreignId: string;
            /** @description The title's ids at every provider that knows it. */
            ids: {
                [key: string]: string;
            };
            title: string;
            /** Format: int32 */
            year: number | null;
            /** @description Address of the poster, served by this application. */
            poster: string | null;
            backdrop: string | null;
            status: components["schemas"]["MediaRequestStatus"];
            /** @description The version of the title the request is for. */
            versionName: string;
            is4k: boolean;
            /** @description The whole title rather than some seasons or albums of it. */
            whole: boolean;
            items: components["schemas"]["MediaRequestItemView"][];
            requestedBy: components["schemas"]["UserBrief"];
            modifiedBy: components["schemas"]["UserBrief"] | null;
            declineReason: string | null;
            /** Format: int64 */
            profileId: number | null;
            /** Format: int64 */
            rootFolderId: number | null;
            tags: number[];
            /**
             * Format: int64
             * @description The library title, once approved.
             */
            titleId: number | null;
            /** Format: int64 */
            versionId: number | null;
            /** @description Made from a watchlist rather than by hand. */
            autoRequested: boolean;
            /**
             * @description What happened last that the requester and approvers should know: why it failed, or
             *     that no search could be started.
             */
            note: string | null;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
        };
        /** @description An account of a media server or of plex.tv, for signing in and importing. */
        MediaServerAccount: {
            /** @description The account's id at the server or at plex.tv. */
            externalId: string;
            /** @description The user name. */
            name: string;
            email: string | null;
            /** @description Address of the account's picture. */
            avatar: string | null;
            isAdmin: boolean;
        };
        /** @description What the server said about itself when it was asked. */
        MediaServerIdentity: {
            serverId: string | null;
            serverName: string | null;
            version: string | null;
        };
        /** @description A media server as it is set up, with what to change about it. */
        MediaServerInput: {
            /** @description At most 200 characters; unique without regard to case. */
            name: string;
            kind: components["schemas"]["MediaServerKind"];
            host: string;
            /** Format: int32 */
            port: number;
            useSsl?: boolean;
            urlBase?: string;
            /** @description Plex token or Jellyfin and Emby API key. Left out, or null, keeps the one that is set. */
            token?: string | null;
            /** @description The address people open the server's own pages at, for links to titles. */
            externalUrl?: string | null;
            enabled?: boolean;
            /** @description Read what was watched, and how often. */
            syncWatchStatus?: boolean;
            /** @description Ask the server to look at the folder of what was just imported. */
            scanOnImport?: boolean;
        };
        /**
         * @description The kind of media server.
         * @enum {string}
         */
        MediaServerKind: "plex" | "jellyfin" | "emby";
        /** @description A library of a media server. */
        MediaServerLibrary: {
            /** Format: int64 */
            id: number;
            /** Format: int64 */
            serverId: number;
            /** @description The server's id of the library. */
            key: string;
            name: string;
            kind: components["schemas"]["MediaServerLibraryKind"];
            enabled: boolean;
            locations: string[];
            /** Format: int64 */
            itemCount: number;
            /** Format: date-time */
            lastScanAt: string | null;
        };
        /** @description Whether a library is synced (and scanned after imports). */
        MediaServerLibraryChange: {
            enabled: boolean;
        };
        /**
         * @description What a library holds.
         * @enum {string}
         */
        MediaServerLibraryKind: "movie" | "show" | "artist" | "other";
        /**
         * @description A media server's view of one title for the request platform: whether it is there, in
         *     which quality, which seasons, and whether it was watched.
         */
        MediaServerPresence: {
            /** Format: int64 */
            serverId: number;
            serverName: string;
            kind: components["schemas"]["MediaServerKind"];
            externalId: string;
            is4k: boolean;
            /** @description For a series: the seasons there are, with how many episodes each has on the server. */
            seasons: components["schemas"]["SeasonPresence"][];
            /** @description For an artist: the albums there are, by MusicBrainz release group. */
            albums: string[];
            /** Format: int32 */
            playCount: number;
            /**
             * Format: int32
             * @description For a series: episodes watched, of all there are.
             */
            viewedCount: number;
            /** Format: int32 */
            childCount: number;
            /** Format: date-time */
            lastPlayedAt: string | null;
            /** @description Where the title is opened in the server's own pages, when that is known. */
            link: string | null;
        };
        /** @description The outcome of trying a media server. */
        MediaServerTest: {
            ok: boolean;
            message: string;
            identity: components["schemas"]["MediaServerIdentity"] | null;
            /** @description The libraries the server has, when it could be asked. */
            libraries: components["schemas"]["FoundLibrary"][];
        };
        /** @description A media server, as the API gives it out: the token is never part of it. */
        MediaServerView: {
            /** Format: int64 */
            id: number;
            name: string;
            kind: components["schemas"]["MediaServerKind"];
            host: string;
            /** Format: int32 */
            port: number;
            useSsl: boolean;
            urlBase: string;
            externalUrl: string | null;
            enabled: boolean;
            syncWatchStatus: boolean;
            scanOnImport: boolean;
            /** @description A token or key is set. */
            hasToken: boolean;
            serverId: string | null;
            serverName: string | null;
            version: string | null;
            /** Format: date-time */
            lastSyncAt: string | null;
            lastError: string | null;
            libraries: components["schemas"]["MediaServerLibrary"][];
        };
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
        /** @description One notification, as raised on the event bus. */
        NotificationEvent: {
            type: components["schemas"]["NotificationType"];
            subject: string;
            message: string;
            image: string | null;
            /** @description The users it is for: the requester or reporter, and those who approve or manage. */
            recipients: number[];
            request: components["schemas"]["MediaRequestView"] | null;
            issue: components["schemas"]["IssueView"] | null;
            comment: components["schemas"]["IssueCommentView"] | null;
        };
        /**
         * @description The events users can be told about. They are raised on the event bus as the resource
         *     `notification`; the notification agents deliver them.
         * @enum {string}
         */
        NotificationType: "requestPending" | "requestAutoRequested" | "requestAutoApproved" | "requestApproved" | "requestDeclined" | "requestAvailable" | "requestFailed" | "issueCreated" | "issueComment" | "issueResolved" | "issueReopened";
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
        /** @description A permission as the interface lists it. */
        PermissionInfo: {
            /**
             * Format: int64
             * @description The permission's bit.
             */
            value: number;
            /** @description Its name, as Overseerr writes it. */
            name: string;
            label: string;
            description: string;
            /**
             * Format: int64
             * @description The permission it is a narrower form of, shown below it.
             */
            parent: number | null;
        };
        /** @description What one person did in one title. */
        PersonCredit: {
            title: components["schemas"]["DiscoverHit"];
            /** @description The part played, for cast. */
            character: string | null;
            /** @description The job done, for crew. */
            job: string | null;
            department: string | null;
            /**
             * Format: int32
             * @description For a series: in how many episodes.
             */
            episodeCount: number | null;
        };
        /** @description A person with everything they were in. */
        PersonDetail: {
            ids: components["schemas"]["BTreeMap"];
            name: string;
            biography: string | null;
            birthday: string | null;
            deathday: string | null;
            placeOfBirth: string | null;
            knownForDepartment: string | null;
            homepage: string | null;
            alsoKnownAs: string[];
            /** Format: double */
            popularity: number | null;
            images: components["schemas"]["Image"][];
            cast: components["schemas"]["PersonCredit"][];
            crew: components["schemas"]["PersonCredit"][];
        };
        /**
         * Format: binary
         * @description The bytes of a picture.
         */
        Picture: string;
        PlexConnection: {
            protocol: string;
            address: string;
            /** Format: int32 */
            port: number;
            uri: string;
            local: boolean;
            relay: boolean;
        };
        /** @description A Plex Media Server the signed-in Plex account can reach, from plex.tv. */
        PlexDevice: {
            name: string;
            clientIdentifier: string;
            owned: boolean;
            version: string | null;
            connections: components["schemas"]["PlexConnection"][];
        };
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
        SeasonPresence: {
            /** Format: int32 */
            season: number;
            /** Format: int32 */
            episodes: number;
            /** Format: int32 */
            watched: number;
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
        UserApiKeyCreated: components["schemas"]["UserApiKeyView"] & {
            /** @description The key. It is not shown again. */
            secret: string;
        };
        UserApiKeyInput: {
            name: string;
        };
        /** @description An API key of a user; the key itself is shown once, when made. */
        UserApiKeyView: {
            /** Format: int64 */
            id: number;
            name: string;
            /** @description The first characters of the key. */
            prefix: string;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            lastUsedAt: string | null;
        };
        /** @description A user as others see them on a request or a comment. */
        UserBrief: {
            /** Format: int64 */
            id: number;
            displayName: string;
            avatar: string | null;
        };
        /** @description Several users changed at once. */
        UserBulkChange: {
            ids: number[];
            /** Format: int64 */
            permissions: number;
        };
        /** @description A change to a user by someone who manages users. Fields left out stay. */
        UserChange: {
            /** @default null */
            username: string | null;
            /** @default null */
            email: string | null;
            /** @default null */
            displayName: string | null;
            /**
             * Format: int64
             * @default null
             */
            permissions: number | null;
            /** @default null */
            disabled: boolean | null;
            /**
             * @description A new password, at least 8 characters.
             * @default null
             */
            password: string | null;
            /** @default null */
            preferences: components["schemas"]["UserPreferences"] | null;
        };
        /** @description A new local user. */
        UserCreate: {
            username: string;
            email?: string | null;
            displayName?: string | null;
            /**
             * @description At least 8 characters. Left out, the user cannot sign in with a password until one
             *     is set.
             */
            password?: string | null;
            /**
             * Format: int64
             * @description Left out, the default permissions.
             */
            permissions?: number | null;
        };
        /** @description A user with their settings. */
        UserDetail: components["schemas"]["UserView"] & {
            preferences: components["schemas"]["UserPreferences"];
            quotas: components["schemas"]["UserQuotaStatus"][];
        };
        UserImport: {
            /** Format: int64 */
            serverId: number;
            /** @description The accounts to import; empty imports every account not imported yet. */
            externalIds?: string[];
        };
        /** @description An account of a media server that can be imported as a user. */
        UserImportCandidate: {
            externalId: string;
            name: string;
            email: string | null;
            avatar: string | null;
            isAdmin: boolean;
            /**
             * Format: int64
             * @description The user it already is, when imported before.
             */
            userId: number | null;
        };
        /** @description What a user's requests of one media type get unless they say otherwise. */
        UserMediaDefaults: {
            /**
             * Format: int64
             * @default null
             */
            profileId: number | null;
            /**
             * Format: int64
             * @default null
             */
            rootFolderId: number | null;
            /**
             * Format: int64
             * @default null
             */
            fourKProfileId: number | null;
            /**
             * Format: int64
             * @default null
             */
            fourKRootFolderId: number | null;
            /** @default [] */
            tags: number[];
        };
        /** @description What a user is told about events, and where. */
        UserNotificationSettings: {
            /**
             * @description The events the user wants to hear about. Empty means every event that concerns them.
             * @default []
             */
            types: components["schemas"]["NotificationType"][];
            /**
             * @description Where email goes, when it is not the user's own address.
             * @default null
             */
            email: string | null;
            /**
             * @description The user's Discord id, to be mentioned.
             * @default null
             */
            discordId: string | null;
            /**
             * @description The Telegram chat to write to.
             * @default null
             */
            telegramChatId: string | null;
            /** @default false */
            telegramSilent: boolean;
            /**
             * @description The Pushover user key.
             * @default null
             */
            pushoverUserKey: string | null;
            /**
             * @description Whether the browser's push notifications are wanted.
             * @default false
             */
            webPush: boolean;
        };
        /** @description A page of users. */
        UserPage: {
            /** Format: int64 */
            page: number;
            /** Format: int64 */
            pageSize: number;
            /** Format: int64 */
            total: number;
            records: components["schemas"]["UserView"][];
        };
        /** @description A user changing their own password. */
        UserPasswordChange: {
            /** @description The present password, when the user has one. */
            current?: string | null;
            password: string;
        };
        /** @description A user's own settings. */
        UserPreferences: {
            /**
             * @description The language of the interface, as a code (`en`, `de`); empty for the browser's.
             * @default
             */
            locale: string;
            /**
             * @description The region Discover lists for this user (ISO 3166); empty for the installation's.
             * @default
             */
            discoverRegion: string;
            /**
             * @description The original languages Discover lists for this user, `|`-separated codes.
             * @default
             */
            originalLanguage: string;
            /**
             * @default {
             *       "discordId": null,
             *       "email": null,
             *       "pushoverUserKey": null,
             *       "telegramChatId": null,
             *       "telegramSilent": false,
             *       "types": [],
             *       "webPush": false
             *     }
             */
            notifications: components["schemas"]["UserNotificationSettings"];
            /**
             * @description Request defaults by media type.
             * @default {}
             */
            defaults: {
                [key: string]: components["schemas"]["UserMediaDefaults"];
            };
            /**
             * @description The user's own request limits by media type; a media type left out uses the
             *     installation's.
             * @default {}
             */
            quotas: {
                [key: string]: components["schemas"]["UserQuotaLimit"];
            };
            /**
             * @description Whether films on the user's Plex watchlist are requested by themselves.
             * @default false
             */
            watchlistSyncMovies: boolean;
            /**
             * @description Whether series on the user's Plex watchlist are requested by themselves.
             * @default false
             */
            watchlistSyncSeries: boolean;
        };
        /** @description A user changing their own name, email and settings. */
        UserProfileChange: {
            displayName?: string | null;
            email?: string | null;
            preferences: components["schemas"]["UserPreferences"];
        };
        /** @description How many requests a user may make in a number of days. A limit of 0 is no limit. */
        UserQuotaLimit: {
            /**
             * Format: int32
             * @description Requests (films, seasons or albums) allowed in the period; 0 for no limit.
             * @default 0
             */
            limit: number;
            /**
             * Format: int32
             * @description The period, in days.
             * @default 0
             */
            days: number;
        };
        /** @description How much of a quota a user has used. */
        UserQuotaStatus: {
            mediaType: string;
            /**
             * Format: int32
             * @description 0 is no limit.
             */
            limit: number;
            /** Format: int32 */
            days: number;
            /** Format: int32 */
            used: number;
            /**
             * Format: int32
             * @description Null without a limit.
             */
            remaining: number | null;
            /** @description Whether the user has reached the limit. */
            restricted: boolean;
            /** @description Whether the limit is the user's own rather than the installation's. */
            own: boolean;
        };
        /** @description A named set of permissions offered when a user is edited. */
        UserRole: {
            id: string;
            name: string;
            description: string;
            /** Format: int64 */
            permissions: number;
        };
        /**
         * @description How a user signs in.
         * @enum {string}
         */
        UserType: "local" | "plex" | "jellyfin" | "emby";
        /** @description A user, as managers and the user themselves see them. */
        UserView: {
            /** Format: int64 */
            id: number;
            username: string;
            displayName: string;
            email: string | null;
            avatar: string | null;
            userType: components["schemas"]["UserType"];
            /** Format: int64 */
            permissions: number;
            isOwner: boolean;
            disabled: boolean;
            hasPassword: boolean;
            plexUsername: string | null;
            mediaServerUsername: string | null;
            /** Format: int64 */
            requestCount: number;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            lastLoginAt: string | null;
        };
        /** @description A title on a user's watchlist. */
        UserWatchlistEntry: {
            /** Format: int64 */
            id: number;
            mediaType: string;
            source: string;
            foreignId: string;
            title: string;
            /** Format: date-time */
            createdAt: string;
        };
        UserWatchlistInput: {
            mediaType: string;
            source?: string | null;
            foreignId: string;
            title: string;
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
    loginEmby: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AuthMediaServerLogin"];
            };
        };
        responses: {
            /** @description Signed in; the session cookie is set */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthMe"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
            /**
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    loginJellyfin: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AuthMediaServerLogin"];
            };
        };
        responses: {
            /** @description Signed in; the session cookie is set */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthMe"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
            /**
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    loginLocal: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AuthLocalLogin"];
            };
        };
        responses: {
            /** @description Signed in; the session cookie is set */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthMe"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    loginPlex: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AuthPlexLogin"];
            };
        };
        responses: {
            /** @description Signed in; the session cookie is set */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthMe"];
                };
            };
            /** @description The visitor has not finished at plex.tv yet */
            202: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
            /**
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    logout: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Signed out */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    getAuthMe: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The user */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthMe"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    createPlexPin: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The PIN */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthPlexPin"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
            /**
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    setupOwner: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AuthSetup"];
            };
        };
        responses: {
            /** @description The owner, signed in; the session cookie is set */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthMe"];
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
    getAuthStatus: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description How to sign in */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthStatus"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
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
    discoverCatalog: {
        parameters: {
            query?: {
                /** @description `movie` or `series`. */
                media?: components["schemas"]["DiscoverMedia"];
                region?: string;
            };
            header?: never;
            path: {
                /** @description `genres`, `languages`, `regions`, `certifications`, `watchProviders` or `watchRegions` */
                catalog: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The choices */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverOption"][];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    discoverCollection: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The collection's id */
                id: string;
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
                    "application/json": components["schemas"]["DiscoverCollection"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    discoverCompany: {
        parameters: {
            query?: {
                /** @description A network rather than a studio. */
                network?: boolean;
            };
            header?: never;
            path: {
                /** @description The company's id */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The company */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverCompany"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    discoverKeyword: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The keyword's id */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The keyword */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverKeyword"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    discoverList: {
        parameters: {
            query?: {
                /** @description `movie` or `series`; left out, trending and search lists hold both. */
                media?: components["schemas"]["DiscoverMedia"];
                /**
                 * @description `trending`, `popular`, `upcoming`, `topRated`, `nowPlaying`, `genre`, `studio`,
                 *     `network`, `keyword`, `language`, `watchProvider`, `recommendations`, `similar`,
                 *     `search`.
                 */
                list?: string;
                /**
                 * @description The genre, studio, network, keyword or streaming service; the title for
                 *     recommendations and similar titles.
                 */
                id?: string;
                /** @description The language, for `language`. */
                code?: string;
                /** @description The region, for `watchProvider`, and the region release dates count in. */
                region?: string;
                /** @description The words, for `search`. */
                term?: string;
                /** @description For `trending`: the week rather than the day. */
                week?: boolean;
                /** @description From 1. */
                page?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description One page of the list */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverResults"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    discoverMusic: {
        parameters: {
            query?: {
                /** @description An artist's name. */
                term?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The artists */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverResults"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    discoverNamed: {
        parameters: {
            query?: {
                /** @description Keywords rather than studios. */
                keywords?: boolean;
                term?: string;
                page?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The matches */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverNamed"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    discoverPerson: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The person's id */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The person */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["PersonDetail"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    discoverRecentlyAdded: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The titles, newest first */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverRecent"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    listDiscoverSliders: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The rows */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverSlider"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    createDiscoverSlider: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DiscoverSliderInput"];
            };
        };
        responses: {
            /** @description The row */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverSlider"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    orderDiscoverSliders: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DiscoverSliderOrder"];
            };
        };
        responses: {
            /** @description The rows */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverSlider"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    resetDiscoverSliders: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The rows */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverSlider"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    updateDiscoverSlider: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the row */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DiscoverSliderInput"];
            };
        };
        responses: {
            /** @description The row */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DiscoverSlider"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    deleteDiscoverSlider: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the row */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Removed */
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    discoverTitle: {
        parameters: {
            query?: {
                /**
                 * @description The provider the id is of; `tmdb` for films and series, `musicbrainz` for music
                 *     when left out.
                 */
                source?: string;
            };
            header?: never;
            path: {
                /** @description The media type */
                mediaType: string;
                /** @description The title's id at the source */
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
                    "application/json": components["schemas"]["DiscoverTitle"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    discoverWatchlist: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the user */
                userId: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The watchlist */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserWatchlistEntry"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    listIssues: {
        parameters: {
            query?: {
                page?: number;
                pageSize?: number;
                /** @description `all`, `open` or `resolved`. */
                filter?: string;
                /** @description `added` or `modified`. */
                sort?: string;
                createdBy?: number;
                mediaType?: string;
                foreignId?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The page */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IssuePage"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    createIssue: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["IssueInput"];
            };
        };
        responses: {
            /** @description The issue */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IssueView"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
            /**
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    updateIssueComment: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the comment */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["IssueCommentInput"];
            };
        };
        responses: {
            /** @description The issue */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IssueView"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    deleteIssueComment: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the comment */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The issue */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IssueView"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    countIssues: {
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
                    "application/json": components["schemas"]["IssueCounts"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getIssue: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the issue */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The issue */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IssueView"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    deleteIssue: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the issue */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Removed */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    commentIssue: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the issue */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["IssueCommentInput"];
            };
        };
        responses: {
            /** @description The issue */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IssueView"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    setIssueStatus: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the issue */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["IssueStatusChange"];
            };
        };
        responses: {
            /** @description The issue */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IssueView"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    listMyApiKeys: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The keys */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserApiKeyView"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    createMyApiKey: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UserApiKeyInput"];
            };
        };
        responses: {
            /** @description The key */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserApiKeyCreated"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    deleteMyApiKey: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the key */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Removed */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    changeMyPassword: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UserPasswordChange"];
            };
        };
        responses: {
            /** @description Changed */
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    getMyProfile: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The user */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserDetail"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    updateMyProfile: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UserProfileChange"];
            };
        };
        responses: {
            /** @description The user */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserDetail"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    listMySessions: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The sessions */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthSessionView"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    revokeMySession: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The session's id as listed */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Ended */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    listMyWatchlist: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The watchlist */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserWatchlistEntry"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    addToMyWatchlist: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UserWatchlistInput"];
            };
        };
        responses: {
            /** @description The entry */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserWatchlistEntry"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    removeFromMyWatchlist: {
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
            /** @description Removed */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    listMediaServers: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The servers */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaServerView"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    createMediaServer: {
        parameters: {
            query?: {
                /** @description For a Plex server: use the token of the Plex account the caller signed in with. */
                usePlexAccount?: boolean;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MediaServerInput"];
            };
        };
        responses: {
            /** @description The server */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaServerView"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    listPlexDevices: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The servers */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["PlexDevice"][];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
            /**
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    testNewMediaServer: {
        parameters: {
            query?: {
                /** @description The saved server whose token is used when none is given. */
                id?: number;
                usePlexAccount?: boolean;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MediaServerInput"];
            };
        };
        responses: {
            /** @description What the server said */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaServerTest"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    getMediaServer: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the server */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The server */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaServerView"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    updateMediaServer: {
        parameters: {
            query?: {
                /** @description For a Plex server: use the token of the Plex account the caller signed in with. */
                usePlexAccount?: boolean;
            };
            header?: never;
            path: {
                /** @description Id of the server */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MediaServerInput"];
            };
        };
        responses: {
            /** @description The server */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaServerView"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    deleteMediaServer: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the server */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Removed */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    listMediaServerAccounts: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the server */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The accounts */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaServerAccount"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    refreshMediaServerLibraries: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the server */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The server */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaServerView"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    setMediaServerLibrary: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the server */
                id: number;
                /** @description Id of the library */
                libraryId: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MediaServerLibraryChange"];
            };
        };
        responses: {
            /** @description The server */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaServerView"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    scanMediaServerLibrary: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the server */
                id: number;
                /** @description Id of the library */
                libraryId: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Asked */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `safe_mode`: safe mode is on, and this would change something on a media server. */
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    syncMediaServer: {
        parameters: {
            query?: {
                /** @description Only what was added since the last sync, rather than everything. */
                recent?: boolean;
            };
            header?: never;
            path: {
                /** @description Id of the server */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The queued command */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Command"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    testMediaServer: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the server */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description What the server said */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaServerTest"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    listMediaRequests: {
        parameters: {
            query?: {
                page?: number;
                pageSize?: number;
                /**
                 * @description `all`, `pending`, `approved`, `processing` (approved, nothing available yet),
                 *     `available`, `unavailable` (not fully available), `declined`, `failed`.
                 */
                filter?: string;
                /** @description `added` (newest first) or `modified`. */
                sort?: string;
                /** @description Only the requests of this user. */
                requestedBy?: number;
                mediaType?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The page */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaRequestPage"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    createMediaRequest: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MediaRequestInput"];
            };
        };
        responses: {
            /** @description The request */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaRequestView"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    listMediaRequestBlocklist: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The blocklist */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaRequestBlock"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    blockMediaRequestTitle: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MediaRequestBlockInput"];
            };
        };
        responses: {
            /** @description The entry */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaRequestBlock"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    unblockMediaRequestTitle: {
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
            /** @description Removed */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    countMediaRequests: {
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
                    "application/json": components["schemas"]["MediaRequestCounts"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description `internal`: something went wrong on the server; its log has the details. */
            500: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listMediaRequestRules: {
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
                    "application/json": components["schemas"]["MediaRequestRule"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    createMediaRequestRule: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MediaRequestRuleInput"];
            };
        };
        responses: {
            /** @description The rule */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaRequestRule"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    updateMediaRequestRule: {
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
                "application/json": components["schemas"]["MediaRequestRuleInput"];
            };
        };
        responses: {
            /** @description The rule */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaRequestRule"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    deleteMediaRequestRule: {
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
            /** @description Removed */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    getMediaRequest: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the request */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The request */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaRequestView"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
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
    updateMediaRequest: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the request */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MediaRequestChange"];
            };
        };
        responses: {
            /** @description The request */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaRequestView"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    deleteMediaRequest: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the request */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Removed */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    approveMediaRequest: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the request */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MediaRequestApproval"];
            };
        };
        responses: {
            /** @description The request, approved or failed with why */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaRequestView"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    declineMediaRequest: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the request */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MediaRequestDecline"];
            };
        };
        responses: {
            /** @description The request */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaRequestView"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    retryMediaRequest: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the request */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The request */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MediaRequestView"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    listUsers: {
        parameters: {
            query?: {
                page?: number;
                pageSize?: number;
                /** @description `created`, `updated`, `requests`, `name`. */
                sort?: string;
                /** @description Part of a name or email. */
                search?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The page */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserPage"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    createUser: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UserCreate"];
            };
        };
        responses: {
            /** @description The user */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserDetail"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    updateUsersBulk: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UserBulkChange"];
            };
        };
        responses: {
            /** @description The ids of the users changed */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": number[];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    importUsers: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UserImport"];
            };
        };
        responses: {
            /** @description The ids of the users made */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": number[];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    listUserImportCandidates: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the media server */
                serverId: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The accounts */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserImportCandidate"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
             * @description `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
             *     not be reached or answered with an error.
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
    listUserPermissions: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The permissions */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["PermissionInfo"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    listUserRoles: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The roles */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserRole"][];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    getUser: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the user */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The user */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserDetail"];
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    updateUser: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the user */
                id: number;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UserChange"];
            };
        };
        responses: {
            /** @description The user */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserDetail"];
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
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    deleteUser: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the user */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Removed */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
    revokeUserSessions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Id of the user */
                id: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description How many sessions ended */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "text/plain": number;
                };
            };
            /**
             * @description `unauthorized`: nobody is signed in, or the credentials are not accepted. With
             *     `setup_required` instead, no owner exists yet.
             */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /**
             * @description `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
             *     have used up what they may request.
             */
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
