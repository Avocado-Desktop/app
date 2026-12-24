/** The local music library. Everything here is invented; edit freely and the UI follows. */

export const MOODS = {
  focus: { title: 'Focus', color: 0xff6fa8dc },
  energize: { title: 'Energize', color: 0xffff7a45 },
  relax: { title: 'Relax', color: 0xff7bc8a4 },
  night: { title: 'Late night', color: 0xff9a7bd6 },
  commute: { title: 'Commute', color: 0xfff2c14e },
  rain: { title: 'Rainy day', color: 0xff5e8c9a },
} as const;
export type Mood = keyof typeof MOODS;

export interface Artist { id: string; name: string; bio: string; listeners: string; moods: Mood[] }
export interface Album { id: string; playlistId: string; title: string; year: number; artist: Artist; tracks: Track[] }
export interface Track { videoId: string; title: string; seconds: number; plays: string; artist: Artist; album: Album }
export interface Playlist { id: string; title: string; description: string; moods: Mood[]; tracks: Track[] }

type AlbumSeed = [title: string, year: number, tracks: [title: string, length: string][]];
interface ArtistSeed { name: string; bio: string; listeners: string; moods: Mood[]; albums: AlbumSeed[] }

const SEED: ArtistSeed[] = [
  {
    name: 'The Night Porters', listeners: '2.1M', moods: ['night', 'rain'],
    bio: 'Four former hotel staff from Leith who write songs about guests they never met. Recorded mostly between 1 and 5 a.m.',
    albums: [
      ['Lobby Music', 2024, [['Key Card', '3:42'], ['Service Lift', '4:05'], ['Room 309 Again', '2:58'], ['Do Not Disturb', '5:11'], ['Late Checkout', '4:27']]],
      ['Continental', 2021, [['Bread Roll', '2:31'], ['Tiny Jam', '3:03'], ['Wake-Up Call', '3:49'], ['Left Luggage', '4:40']]],
    ],
  },
  {
    name: 'Mira Okonedo', listeners: '5.8M', moods: ['relax', 'night'],
    bio: 'Singer and harpist. Her second record was written on a borrowed instrument that was missing six strings.',
    albums: [
      ['Six Strings Short', 2025, [['Borrowed', '3:16'], ['Hollow Tuning', '4:22'], ['Salt on the Sill', '3:38'], ['Aunt Ada', '2:47'], ['Give It Back', '5:02']]],
      ['Warm Side of the Glass', 2022, [['Condensation', '3:29'], ['Kettle', '2:55'], ['Your Coat, My Chair', '4:13'], ['Porch Light', '3:51']]],
    ],
  },
  {
    name: 'Gantry', listeners: '940K', moods: ['energize', 'commute'],
    bio: 'Dockside techno duo. Every kick drum on their records is a real shipping container.',
    albums: [
      ['Forty-Foot High Cube', 2025, [['Twistlock', '6:12'], ['Reach Stacker', '5:44'], ['Lashing Rod', '7:01'], ['Bay 14', '5:20']]],
      ['Tare Weight', 2023, [['Demurrage', '6:33'], ['Bill of Lading', '4:58'], ['Slack Tide', '7:26'], ['Bonded Store', '5:39']]],
    ],
  },
  {
    name: 'Paper Weather', listeners: '3.3M', moods: ['rain', 'focus'],
    bio: 'Ambient project built from barograph readings and a slightly broken upright piano.',
    albums: [
      ['Isobars', 2024, [['1013', '5:55'], ['Falling Slowly', '6:40'], ['Occluded Front', '7:18'], ['Trace', '4:09']]],
      ['Small Craft Advisory', 2020, [['Viking, North Utsire', '4:44'], ['Good, Occasionally Poor', '5:31'], ['Veering Four', '6:06']]],
    ],
  },
  {
    name: 'Lucía Ferrán', listeners: '7.4M', moods: ['energize', 'commute'],
    bio: 'Pop songwriter from Valencia with a background in competitive table tennis. The backing claps are real rallies.',
    albums: [
      ['Match Point', 2025, [['Topspin', '2:49'], ['Deuce', '3:07'], ['Net Cord', '2:36'], ['Doble Falta', '3:21'], ['Cambio de Lado', '3:58']]],
      ['Verano en Bucle', 2023, [['Persiana', '3:02'], ['Horchata', '2:44'], ['Siesta Rota', '3:33'], ['Última Playa', '4:10']]],
    ],
  },
  {
    name: 'Desk Fan Orchestra', listeners: '610K', moods: ['focus', 'relax'],
    bio: 'Eleven players, eleven fans, one extension lead. Instrumental music for getting things done in warm rooms.',
    albums: [
      ['Oscillate', 2024, [['Speed One', '4:16'], ['Speed Two', '4:16'], ['Speed Three', '4:16'], ['Paperweights Required', '5:48']]],
      ['Extension Lead', 2022, [['Daisy Chain', '3:57'], ['Not to Code', '4:31'], ['Fuse Box Waltz', '3:12']]],
    ],
  },
  {
    name: 'Cold Brew Cassette', listeners: '1.7M', moods: ['focus', 'commute', 'rain'],
    bio: 'Beats dubbed to tape, left in a fridge overnight, and played back.',
    albums: [
      ['Side B Only', 2025, [['Steep', '2:12'], ['Coarse Grind', '1:58'], ['Fridge Hum', '2:25'], ['Paper Filter', '2:07'], ['Twelve Hours', '3:00']]],
      ['Loyalty Card', 2023, [['Nine Stamps', '2:19'], ['Tenth One Free', '2:33'], ['Oat', '1:46']]],
    ],
  },
  {
    name: 'Harrow & Vane', listeners: '1.2M', moods: ['relax', 'rain'],
    bio: 'Folk duo and part-time weathercock restorers. Tour exclusively by towns with working spires.',
    albums: [
      ['Spire Season', 2024, [['Gilt and Copper', '3:44'], ['Due West', '4:18'], ['Ladder Song', '2:59'], ['The Rooster at St Anne’s', '5:06']]],
      ['Field Repairs', 2021, [['Baler Twine', '3:26'], ['Gatepost', '3:41'], ['Long Acre', '4:52']]],
    ],
  },
];

const slug = (s: string) => s.normalize('NFD').replace(/[^a-zA-Z0-9]+/g, '').toLowerCase();
const parseLength = (s: string) => s.split(':').reduce((total, part) => total * 60 + Number(part), 0);

/** Stable 32-bit hash (FNV-1a), used for fake ids, play counts and cover art. */
export function hash(s: string): number {
  let h = 0x811c9dc5;
  for (const c of s) h = Math.imul(h ^ c.codePointAt(0)!, 0x01000193);
  return h >>> 0;
}
/** YouTube video ids are 11 characters from the base64url alphabet. */
const videoId = (s: string) => (hash(s).toString(36) + hash(`${s}#`).toString(36)).padEnd(11, '0').slice(0, 11);

export const artists: Artist[] = [];
export const albums: Album[] = [];
export const tracks: Track[] = [];

for (const seed of SEED) {
  const artist: Artist = { id: `UC${slug(seed.name)}`, name: seed.name, bio: seed.bio, listeners: seed.listeners, moods: seed.moods };
  artists.push(artist);
  for (const [title, year, songs] of seed.albums) {
    const key = slug(title);
    const album: Album = { id: `MPREb_${key}`, playlistId: `OLAK5uy_${key}`, title, year, artist, tracks: [] };
    albums.push(album);
    for (const [name, length] of songs) {
      const id = videoId(`${key}/${name}`);
      const track: Track = { videoId: id, title: name, seconds: parseLength(length), plays: `${1 + (hash(id) % 480)}M`, artist, album };
      album.tracks.push(track);
      tracks.push(track);
    }
  }
}

/** Picks every track by artists with one of the moods, interleaved so neighbours differ. */
function mix(moods: Mood[], count: number): Track[] {
  return tracks
    .filter((t) => t.artist.moods.some((m) => moods.includes(m)))
    .sort((a, b) => hash(moods.join() + a.videoId) - hash(moods.join() + b.videoId))
    .slice(0, count);
}
const playlist = (title: string, description: string, moods: Mood[], count: number): Playlist => ({
  id: `PL${slug(title)}`, title, description, moods, tracks: mix(moods, count),
});

export const playlists: Playlist[] = [
  playlist('Inbox Zero', 'Nothing with words. Nothing that builds. Just enough motion to keep you typing.', ['focus'], 16),
  playlist('Last Train Home', 'For the 00:14 and everyone asleep on it.', ['night', 'commute'], 18),
  playlist('Rain Delay', 'Play is suspended. Pavilion music while the covers are on.', ['rain'], 15),
  playlist('Leg Day', 'Shipping containers and table tennis, at 128 beats per minute.', ['energize'], 14),
  playlist('Slow Sunday', 'Two coffees in, no plans.', ['relax'], 16),
  playlist('Platform 9', 'Get there without remembering the journey.', ['commute'], 14),
  playlist('Lamp On, Phone Off', 'Quiet voices for the end of the day.', ['night', 'relax'], 17),
  playlist('Deep Work, Shallow Sea', 'Drifting instrumentals, pressure falling slowly.', ['focus', 'rain'], 20),
];

const by = <T>(items: T[], key: (item: T) => string) => new Map(items.map((i) => [key(i), i]));
export const artistById = by(artists, (a) => a.id);
export const albumById = by(albums, (a) => a.id);
export const albumByPlaylistId = by(albums, (a) => a.playlistId);
export const playlistById = by(playlists, (p) => p.id);
export const trackById = by(tracks, (t) => t.videoId);
