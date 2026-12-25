# Moving to Mediarr

Mediarr imports existing installs of **Sonarr, Radarr, Lidarr, Prowlarr, Bazarr, Jellyseerr and
Overseerr**: the library with what is monitored, the files already on disk, profiles, custom
formats, indexers, download clients, notifications, import lists, history, blocklists, tags,
subtitle settings and history, users and requests. Nothing is downloaded again and no file is
moved or renamed. A few things have to be set up again; they are listed under
[What is not brought over](#what-is-not-brought-over).

The import is built so that it cannot harm the installs you have:

- **The installs are only read**: over their API with GET requests, or from a copy of their
  database opened read-only. Nothing is ever sent that changes them.
- **Mediarr goes into safe mode** before a real import, and stays there until you lift it. In
  safe mode it changes no file in the library or the downloads and sends nothing that changes
  state to download clients or media servers. Both setups can run side by side while you
  compare them.
- **A dry run comes first**: it reads everything and reports what would be imported, without
  changing anything.

The usual path is: [prepare](#before-you-start), [dry run](#the-dry-run),
[import](#importing), [compare in safe mode](#living-with-both),
[cut over](#cutting-over).

## Before you start

1. Install Mediarr ([install.md](install.md)) on a machine that sees the media and download
   folders. The files are adopted where the installs say they are. When Mediarr sees a folder
   at another path than the installs do (Radarr has the movies at `/smbshares/movies`, Mediarr
   at `/mnt/movies`), give a [folder mapping](#folder-mappings); otherwise use the same paths,
   or in Docker the same container paths as the old containers.
2. Start Mediarr once and create the owner account. Without one, the owner of Jellyseerr or
   Overseerr becomes the owner here, and the import is refused when they have a password there,
   because it cannot be read and nobody could sign in afterwards. When Mediarr's SQLite database is
   kept outside the data directory (`--sqlite-path`), move it in first: an import needs it there
   ([safe mode](configuration.md#safe-mode)).
3. Enter your [metadata provider keys](configuration.md#metadata-provider-keys) in Settings ›
   Metadata, before the import. When a Sonarr is among the installs, **TheTVDB** needs one: Sonarr
   numbers seasons and episodes as TheTVDB does, and other sources number many series
   differently. Without a key that works, these series stay as they were imported, with no new
   episodes or dates, and System › Health says that a key is needed.
4. Note each install's address (with its URL base, like `192.168.1.10:8989/sonarr`) and API key
   (Settings › General in each install). The address needs no `http://` or `https://`: Mediarr
   tries https first, then http, and keeps the one the install answers on.
5. Optional: list the installs and their download clients in a read-only services file
   (`.env.live`, see [configuration.md](configuration.md#read-only-services)). Mediarr then
   refuses, for the whole process, anything but reading from those hosts, and the wizard and
   the command line can name an install by its entry (`RADARR`, `RADARR_2`) instead of
   repeating its address and key. In Docker, put the file in `/config` and set
   `MEDIARR_LIVE_ENV=/config/.env.live`. List the services by IP address, or by a name that
   the machine or container Mediarr runs in can look up: while a listed name has no address,
   Mediarr refuses requests to public addresses too, and no metadata arrives. Outside safe mode
   the file also shuts off every address on your network that it does not list, so it has to go
   at the [cutover](#cutting-over).

### What can be read how

"Everything" is everything the import takes over, without
[what is not brought over](#what-is-not-brought-over).

| Install | Over its API | From a database copy |
|---|---|---|
| Sonarr, Radarr, Lidarr | everything | everything |
| Prowlarr | everything | everything |
| Bazarr | everything | not its settings and provider accounts, which Bazarr keeps in `config.yaml` |
| Jellyseerr, Overseerr | everything | not their settings and media server connections, which they keep in `settings.json` |

A database copy (`sonarr.db`, `radarr.db`, `lidarr.db`, `prowlarr.db`, `bazarr.db`, `db.sqlite3`)
is useful when an install is no longer running. Copy the file while the install is stopped;
Mediarr opens the copy read-only. An install that stopped cleanly leaves no `-wal` file beside
its database. When one is there, the newest records are in it and not in the database file, and
Mediarr refuses a copy that has one with something in it. Start the install and stop it again
before copying. When it cannot be started any more, copy the `-wal` file along and fold it into the
copy: `sqlite3 radarr.db "PRAGMA wal_checkpoint(TRUNCATE)"`.

Over an API, installs do not give out their secrets: download client passwords, indexer API
keys and notification tokens come back masked. Those records are imported without the secret
and listed in the report, so that you can fill them in. A download client, import list or indexer
that does not work without its secret is imported switched off; switch it on after entering it.

The blocklists of Sonarr, Radarr and Lidarr come over an API without the hash, the size and the
publishing time of a release. Such an entry keeps out every release of its name from the same
indexer. One from a database copy has them, and keeps out that one release.

Each film and series keeps the subtitle profile it has in Bazarr, or none when it has none there, as
long as its title is in the library: import the Radarr and Sonarr that Bazarr serves in the same run
or before it. A profile you have already chosen in Mediarr stays.

The request limits of Jellyseerr and Overseerr become Mediarr's, both the general ones and those of
a user. Mediarr counts over at most 365 days, so a limit without a period counts over 365 days.

### What is not brought over

These are not read at all, and the report does not list them. Set them up again in Mediarr:

- what belongs to one user of Jellyseerr or Overseerr: their languages, places to be notified at,
  watchlist, and whether their Plex watchlist is requested (Users, on the page of the user, and each
  user's own profile);
- how Sonarr and Radarr clean the library of titles that are on no import list. Set *Clean library
  level* under Settings › Import lists with care: Mediarr has one level for movies, series and music
  together, so what Radarr did to movies alone would remove series and artists too;
- the auto-tagging rules of Sonarr, Radarr and Lidarr (Settings › Tags; the tags that titles
  already have do come along);
- saved custom filters, and the settings for metadata files such as Kodi's `.nfo` files;
- the custom Discover rows and override rules of Jellyseerr and Overseerr (Settings › Users:
  Discover rows and Request rules), their blocklisted titles (the Request blocklist at the end of
  the Requests page), and their connection to Tautulli (Settings › Users);
- Bazarr's blacklist of subtitles, and Prowlarr's history and statistics;
- each application's own sign-in, address and interface settings.

The report lists these:

- The **notifications of Jellyseerr, Overseerr and Bazarr** (Discord, Telegram, mail and so on): add
  them under Settings › Connect. Those of the other applications are imported.
- **Collections that a second Radarr install monitors**, such as `4k`: Mediarr adds the films of a
  collection as the usual version, so only the collections of the default install stay monitored. One
  whose root folder was not imported is left out too. Choose its folder under Movies › Collections
  and monitor it there.
- **Import lists of Trakt, Spotify, Simkl and MyAnimeList** need an application of your own,
  registered at the service (its client ID, and the secret where one is asked for). The other
  programs use one of theirs, which Mediarr cannot use, so such lists are reported as not imported:
  add them again under Settings › Import lists, where each says at which page to register.

## Several installs of one application

Two Radarr installs (one for 1080p, one for 4K) or two Sonarr installs (TV and anime) become
**one library with versions**: each title they share is one title in Mediarr with a version
per install, each with that install's root folder, quality profile and monitored state. Titles
only one install has get only that version.

Give each install after the first an **instance name**: `4k`, `anime`, `uhd-remux`. The
install without one is the default instance and its versions get the media type's usual
version name; the others are named after the instance (`4k` becomes `4K`, `anime` becomes
`Anime`). Profiles, custom formats and import lists of the same name are merged when they are the
same, and imported side by side with the instance added to the name when they differ, so that
each version keeps the profile it had. A title has one delay profile, so of two installs' delay
profiles for the same titles the first stays, and the report lists what the other had differently.

When only one of the installs changes a **quality profile** they share, the next import gives that
install a copy of its own (`HD (radarr-4k)`) and moves its titles to it; those of the other keep what
they have. A custom format, a Prowlarr app profile or a Bazarr language profile they share changes
only once it was changed in the same way at all of them. Until then it stays as it is, and the report
names the install that wants it otherwise. An import of only one of the installs counts the others as
not having the change.

Keep the name of an install from one run to the next. Under another name it counts as another
install: its titles are then left out, because the folder they are in belongs to the install of
the earlier run, and the report says under which name to import it.

Every **download client** record of an install becomes a client here. Two records of one install
stay two clients even when both point at the same program, such as one for TV and one tagged for
anime: each keeps its own category and tags. Records of different installs that point at the same
program (the same kind, host and port) become one client with a category per media type, as long
as their tags are the same; with different tags they stay apart too. In a client made from
several records:

- the priority is that of the first record;
- completed and failed downloads are removed only when every install removes them (Prowlarr has
  no such setting and does not count);
- when two installs of one application use different categories, the first one is kept.

The report lists every value that was not taken.

Mediarr uses a download client for movies, series and music alike. When Lidarr had only a torrent
client and Radarr has SABnzbd, music is sent to SABnzbd as well. The report names each such client
with the category Mediarr uses there. Make that category in SABnzbd, which files a download under its
default category while it does not know the given one.

A **notification** hears of the kind of media its install is for: a chat channel of Radarr's hears of
movies. When two installs have one of the same name for the same place, such as Radarr and Sonarr for
one channel, it becomes one that hears of both. Two Radarrs that tell the same channel get one
notification whatever theirs are called, so that no movie is told twice. The media types of each can
be changed under Settings › Connect.

When Prowlarr is among the installs, indexers come from Prowlarr: the copies Prowlarr synced
into Sonarr, Radarr and Lidarr are matched with Prowlarr's instead of being imported twice.
Indexers an application has of its own are imported from it. When it is not among them, the
connection test finds the Prowlarr the installs sync from and offers to add it.

Eight of Prowlarr's definitions are [not bundled with
Mediarr](configuration.md#indexer-definitions-of-your-own). An indexer that uses one is imported
with its settings and stays in the list, but is not used until a file of that name, such as
`tr4ker.yml`, is in `Definitions/Custom/` of Mediarr's data directory. Prowlarr keeps its copies in
the folder `Definitions` of its own data directory. Choices from a list, such as the order of
results, are set again after that; the report names them.

A download client that is already in Mediarr with the same kind, name and tags (one added by hand,
or reached under another address) is taken as the same client: it keeps the connection it has
here and only gains what it lacks, such as a category for another media type. A client that an
earlier import made from two installs, although they give it different tags, is parted when both
are in the same run: the first install keeps it, and the other gets one of its own.

### Installs that use the same folder name

Two installs in Docker often both call their library `/movies`, although these are different
folders on the host. In one run Mediarr cannot tell them apart, because a
[folder mapping](#folder-mappings) for `/movies` holds for every install of the run. A title
whose folder another install of the same application already brought in is then skipped for the
second install, and the report says so. Import such installs in **runs of their own**, each with
its own mapping:

```sh
mediarr_cli migrate --map-folder /movies=/srv/media/movies \
  --from radarr=http://192.168.1.10:7878,KEY --from prowlarr=http://192.168.1.10:9696,KEY
mediarr_cli migrate --map-folder /movies=/srv/media/movies-4k \
  --from radarr-4k=http://192.168.1.10:7879,KEY --from prowlarr=http://192.168.1.10:9696,KEY
```

(`mediarr_cli` is explained under [The command line](#the-command-line).) In the wizard, import
the first install, then change the installs and the mapping and import
again. Give each install the same instance name every time, and add Prowlarr to every run when
the installs get their indexers from it, so that those are not imported a second time. To bring
in recent changes later, repeat all of the runs.

## Folder mappings

An install usually runs on another machine or in a container, and names its folders as it sees
them (`/smbshares/movies`, `/data/tv`, `D:\Films`). A folder mapping says where such a folder is
on this machine, as *their folder* = *folder here*: `/smbshares/movies` = `/mnt/movies`. Every
path read from the installs (titles, root folders, files, the folders of a blackhole download
client, the script a notification runs, the folder a media server connection maps from) goes through
the mappings before anything is imported; the innermost matching folder wins, and a path no mapping
covers is kept as it is. A mapping of `/` holds for everything. Windows folders are matched without
regard to case or slash direction. A script, or a folder of a blackhole client, that is not on this
machine is listed in the report.

The mappings of a run hold for all of its installs, and a folder can be mapped only once. Installs
that use the same name for different folders need
[runs of their own](#installs-that-use-the-same-folder-name).

A title whose folder no root folder here contains (a disk this machine does not have) is still
imported, without a root folder, at its path. It is attached to a root folder as soon as one
that contains the path is added, so the mapping or the mount can also be sorted out after the
import.

## The wizard

Settings › **Migrate from arr apps** in the web interface (the first settings tab, and a card
on the Home page until something has been migrated) takes you through it, while Mediarr runs:

1. **Add the installs.** For each: the application, an instance name for the second install of
   an application, and how to read it: its API (address and API key), an entry of `.env.live`,
   or a database copy (a path on the server). "Add every entry of .env.live" fills the list
   from the file. Keys are held in memory for this plan only and never stored. The browser
   remembers the addresses (never the keys), so they are still there after a restart. Below
   the installs, *Folders on this machine* takes the [folder mappings](#folder-mappings).
2. **Test each connection.** One GET request to each install asks what it is and which version
   it runs; a database copy is opened and looked at. If the installs sync their indexers from
   a Prowlarr that is not in the list, the page names it and adds it at the address the
   installs use; change the address if this machine reaches it another way, and give its key.
3. **Dry run.** Reads everything and reports what would be imported, merged and skipped. *Import
   everything again*, for this step and the next, is explained under [Importing](#importing).
4. **Import.** Asks for confirmation, puts this instance into safe mode once at least one install
   has been read, and imports.
5. **Reports and history.** Every dry run and import is kept with its report, and can be
   exported as JSON or Markdown.

## The command line

`mediarr migrate` does the same while Mediarr is **stopped** (it takes the data directory for
itself, as the running application does, so it stops at once if Mediarr is running). Give the
same data directory and database options the application uses, before `migrate`, and run it as
the user Mediarr runs as. The examples are for the systemd service, whose user and settings this
function gives the command ([more about it](configuration.md#with-the-systemd-service)):

```sh
mediarr_cli() {
  sudo systemd-run --quiet --pipe --wait --collect --description='Mediarr command' \
    -p User=mediarr -p EnvironmentFile=-/etc/mediarr/mediarr.env \
    /usr/local/bin/mediarr --data-dir /var/lib/mediarr "$@"
}
```

Elsewhere, write `mediarr --data-dir DIR` where they say `mediarr_cli`.

```sh
mediarr_cli migrate --dry-run \
  --from radarr=http://192.168.1.10:7878,0123456789abcdef0123456789abcdef \
  --from radarr-4k=http://192.168.1.10:7879,fedcba9876543210fedcba9876543210 \
  --from sonarr=http://192.168.1.10:8989,00112233445566778899aabbccddeeff \
  --from prowlarr=http://192.168.1.10:9696,ffeeddccbbaa99887766554433221100 \
  --from bazarr=http://192.168.1.10:6767,0f1e2d3c4b5a69788796a5b4c3d2e1f0 \
  --from jellyseerr=http://192.168.1.10:5055,c0ffee00c0ffee00c0ffee00c0ffee00
```

| Flag | Meaning |
|---|---|
| `--from NAME=URL,KEY` | An install read over its API. `NAME` is the application (`radarr`, `sonarr`, `lidarr`, `prowlarr`, `bazarr`, `jellyseerr`, `overseerr`), with an instance after a dash: `radarr-4k`, `sonarr-anime`. |
| `--from ENTRY` | An install named in `.env.live`, such as `RADARR` or `SONARR_2`: its address and key are read from there. |
| `--sqlite PATH` or `--sqlite NAME=PATH` | A database copy. Without `NAME`, the application is told from the tables. |
| `--map-folder THEIRS=HERE` | A [folder mapping](#folder-mappings): where a folder the installs name is on this machine, such as `/smbshares/movies=/mnt/movies`. |
| `--dry-run` | Read everything and report, import nothing. |
| `--overwrite` | Import everything again, over what was changed or removed in Mediarr since. See [Importing](#importing). |
| `--markdown` | Print the whole report as Markdown instead of a summary. |

The flags that name something can be repeated. The summary lists, per install and kind of record,
how many were found, imported, merged, unchanged, left removed, skipped and failed, and how many
settings had no place in Mediarr and how many credentials were not given out. The exit status is 0
when the run completed. A run that could read none of its installs fails: it imports nothing and does
not turn safe mode on. One that could read only some of them completes, and names the others.

**Keys on the command line are recorded**: `sudo` writes the commands it runs to the system log,
and your shell keeps them in its history. To leave the keys out, use the wizard, or put the
installs into a [read-only services file](configuration.md#read-only-services) and name its
entries: `--from RADARR --from SONARR`. For the systemd service, make it
`/var/lib/mediarr/.env.live`, readable by `mediarr` alone (`sudo chown mediarr:mediarr` and
`sudo chmod 600`), and add `MEDIARR_LIVE_ENV=/var/lib/mediarr/.env.live` to
`/etc/mediarr/mediarr.env`.

```sh
# The full report of a dry run, to read at leisure:
mediarr_cli migrate --dry-run --markdown --from RADARR --from SONARR > dry-run.md

# Installs on another machine, whose folders are mounted here elsewhere:
mediarr_cli migrate --from RADARR --from SONARR \
  --map-folder /smbshares/movies=/mnt/movies --map-folder /smbshares/tv=/mnt/tv

# Importing from database copies of installs that no longer run:
mediarr_cli migrate --sqlite /backups/radarr.db --sqlite sonarr-anime=/backups/sonarr-anime.db
```

With Docker, run it in a one-off container on the same volume while the main container is
stopped:

```sh
docker compose stop mediarr
docker compose run --rm mediarr migrate --dry-run --from radarr=http://192.168.1.10:7878,KEY
docker compose start mediarr
```

## The dry run

A dry run reads every install completely and goes through every step of the import without
writing anything. Its report has:

- **Installs**: whether each was read, and its version.
- **Counts**: per install and kind of record (titles, versions, files, profiles, custom
  formats, indexers, download clients, history, and so on): found, would import, would merge
  (already in Mediarr from an earlier run or from another install), unchanged and left removed (see
  [Importing](#importing)), skipped and failed, each skipped and failed record with its reason. The
  dry run also finds what the import would refuse, such as a root folder inside another one or a
  download client whose settings do not fit. Common reasons: a title without a TMDB, TVDB or
  MusicBrainz id; a file the install lists that is not at its path from Mediarr's view; a title in
  the same folder as one of another install of the application
  ([how to import both](#installs-that-use-the-same-folder-name)). A title that the install could
  not be asked for completely, because it was too busy to answer, is left as it is in Mediarr and
  listed as failed: import again.
- **Settings with no place in Mediarr**: settings of the installs that Mediarr has no
  equivalent for, or a second install's value where Mediarr keeps one value for all (naming
  per media type, media management), with the value that was kept.
  The list also names each folder whose titles came over without a root folder, with how many
  titles are in it: add it as a root folder once it is reachable here, or map it. A folder
  mapping that is missing shows up here.
- **Credentials the installs did not give out**: records that will need their secret filled
  in.

When something would keep the import from being made at all, such as nobody who could sign in as the
owner afterwards, the message of the dry run ends with *the import itself will be refused* and the
reason.

Read the skipped and failed lists. Most issues are fixed on Mediarr's side (a folder mapping,
a mount) or in the old install (an unmatched title), followed by another dry run.

## Importing

The real import runs the same steps and writes. Before it writes anything, Mediarr marks its data
for safe mode: the database and the data directory carry the mark, and from then on Mediarr runs on
this data only in safe mode, whatever its options say.

The import can be run again at any time. Mediarr remembers what each record of an install became and
what the install said of it, so a later run makes nothing twice:

- **What is new in the installs** is added.
- **What was changed at an install** since the last run is taken over, and the report names it under
  *Brought up to date*. When you changed the same record in Mediarr too, the values of the install
  win; of a title only what was changed there is written (its folder, monitoring, quality profile,
  settings or tags).
- **A title that was removed at an install** stays in Mediarr with its files, but the version that
  install brought is no longer monitored, so it is not downloaded again. The report names it under
  *Brought up to date*. When you changed its monitoring or its folder in Mediarr, it stays monitored
  and is only named. When more than half of the titles of an install are gone at once, nothing is
  changed. A title that another install of the application has now, in the same folder, goes on as
  that install says.
- **What several installs share**, such as a download client, a notification or a media server,
  follows them when the same was changed at all of them in one run. What only one of them changed is
  named in the report.
- **Everything else stays as it is in Mediarr**: what you changed stays changed, and what you removed
  stays removed (*Left removed* in the report).
- **Requests, issues with their comments, and the permissions and limits of the users the import
  added** follow Jellyseerr or Overseerr only where you have not changed them in Mediarr. The report
  lists those that were left.
- **A file the old program has replaced or deleted** is taken out of the library when it is also gone
  from the disk. No file is deleted.

What a record had to do without because something else could not be imported is filled in by a later
import that has it, unless you have chosen something else since. This holds for the quality profile of
a title, the score of a custom format in a profile, the indexer of a release profile, and the root
folder and profile of an import list.

Versions of Mediarr before the first release did not note what the installs said. The first import
after an update from one of them therefore writes everything again, over what you changed since, and
brings back what you removed, except titles. The dry run says so when that is the case, and later
imports leave both alone.

To have the state of the installs back over all of that, turn on *Import everything again* in the
wizard, or give the command `--overwrite`. What you changed is then written over, and what you removed
comes back. Users, requests and issues you changed stay as they are even then, and requests, issues,
history and blocked releases you removed stay removed.

Settings without a place in Mediarr and credentials to enter are listed again only when they changed
at the install.

What counts as changed is what the import reads. With another folder mapping the paths differ, so the
titles, files and folders it touches are written again. An install that was read from a database copy
before and is read over its API now, or the other way round, can count as changed in many places:
read it the same way each time.

Run the import again just before the cutover to pick up recent changes, and look through the failed
titles of that last run: what is listed there has not been brought up to date. An import that stops
part way can simply be started again.

## Living with both

In safe mode Mediarr shows the imported library, searches indexers (but not those with
[a proxy of their own](configuration.md#safe-mode)), follows the queue of the download clients,
takes requests and reports what it would do, but it does not grab, import, rename, delete, or tell
media servers to scan. It sends no notifications either: nobody is told
of a new request, so look at the requests page now and then. The old installs keep doing the
work and sending theirs. This is the time to:

- compare the library, wanted lists and calendars with the old installs;
- fill in the credentials listed in the report (download client passwords, indexer keys,
  notification tokens), and any metadata provider key that is still missing (Settings ›
  Metadata), TheTVDB's above all: series from Sonarr are not brought up to date without it;
- set up [what is not brought over](#what-is-not-brought-over), above all the notifications that
  Jellyseerr, Overseerr or Bazarr sent;
- check the root folders, profiles and versions of a few titles of each install, and correct what is
  wrong in Mediarr: [a later import](#importing) leaves your corrections alone;
- add users who did not come from Jellyseerr or Overseerr, and set up sign-in.

System › Status shows that safe mode is on.

## Cutting over

When Mediarr shows what you expect, hand the work over to it:

1. **Run the import once more** to bring in what changed since the last run, and look at what the
   report names under *Brought up to date*.
2. **Stop the old installs**, or at least turn off their automation (RSS sync, searches,
   completed download handling, import lists). Two programs grabbing and importing for the
   same library would fight over the same downloads. What they still had on its way is imported by
   Mediarr, which goes by its name, when it is in a category Mediarr uses in that download client.
3. **Stop Mediarr.**
4. **Remove the read-only services file**, the whole of it, and `MEDIARR_LIVE_ENV` if you set
   that. Taking out the entries of the download clients and media servers is not enough: while
   a file is there, Mediarr refuses every address on this machine and your network that the
   file does not list, so it could not reach them at all
   ([read-only services](configuration.md#read-only-services)). The same goes for a download client
   or media server that you add to Mediarr later.
5. **Lift safe mode** with the same data and database options the application uses:

   ```sh
   # systemd (mediarr_cli: see "The command line"); elsewhere: mediarr --data-dir DIR ...
   mediarr_cli lift-safe-mode --real-data-may-change
   # Docker:
   docker compose run --rm mediarr lift-safe-mode --real-data-may-change
   ```

   The flag is required: it says that you know Mediarr will from then on change real files and
   real programs. Lifting is only possible from the command line, on the stopped application.
6. **Remove `--safe-mode` / `MEDIARR_SAFE_MODE`** from the options if you had set it.
7. **Start Mediarr.** It now grabs, imports, renames, talks to download clients and media
   servers, and sends notifications. Try each notification under Settings › Connect: in
   safe mode they could not be tried.
8. **Point other programs at Mediarr**: download clients' category paths if they changed,
   programs that used Prowlarr's Newznab and Torznab feeds (Mediarr serves them in the same
   form, `/<indexer id>/api` with an `apikey` parameter, where the id is the indexer's id in
   Mediarr and the key a Mediarr API key), and anything that called the old
   installs' APIs.

Keep the old installs' data (and a Mediarr backup from before the cutover) until you are sure.
Such a backup still holds the mark of safe mode, so it can only be restored
[in safe mode](configuration.md#backups).
If something is wrong, stop Mediarr and start the old installs again: nothing of theirs was
changed by the import.
