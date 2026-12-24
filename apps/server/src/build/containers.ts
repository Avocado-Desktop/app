import type { BrowseResponse, Endpoint, NextContinuation, Node, RendererNode, Text } from '@sdui/innertube-types';
import { MOODS, type Mood } from '../catalog/seed.ts';
import { encodeToken } from '../token.ts';
import { browse, button, run, text } from './atoms.ts';

interface ShelfOptions { strapline?: string; more?: Endpoint; perColumn?: number }
export const carousel = (title: string, contents: RendererNode[], { strapline, more, perColumn }: ShelfOptions = {}): Node<'musicCarouselShelfRenderer'> => ({
  musicCarouselShelfRenderer: {
    header: {
      musicCarouselShelfBasicHeaderRenderer: {
        title: text(run(title, more)),
        ...(strapline && { strapline: text(strapline) }),
        headerStyle: 'MUSIC_CAROUSEL_SHELF_BASIC_HEADER_STYLE_DEFAULT',
        ...(more && { moreContentButton: button('More', more) }),
      },
    },
    contents,
    itemSize: 'COLLECTION_STYLE_ITEM_SIZE_MEDIUM',
    ...(perColumn && { numItemsPerColumn: String(perColumn) }),
  },
});

export const shelf = (title: string, contents: RendererNode[], bottom?: { text: string; endpoint: Endpoint }): Node<'musicShelfRenderer'> => ({
  musicShelfRenderer: { title: text(title), contents, ...(bottom && { bottomText: text(bottom.text), bottomEndpoint: bottom.endpoint }) },
});

export const grid = (title: string, items: RendererNode[]): Node<'gridRenderer'> => ({
  gridRenderer: { header: { gridHeaderRenderer: { title: text(title) } }, items },
});

export const message = (value: Text): Node<'itemSectionRenderer'> => ({ itemSectionRenderer: { contents: [{ messageRenderer: { text: value } }] } });

export const moodButton = (mood: Mood): Node<'musicNavigationButtonRenderer'> => ({
  musicNavigationButtonRenderer: {
    buttonText: text(MOODS[mood].title),
    solid: { leftStripeColor: MOODS[mood].color },
    clickCommand: browse('FEmusic_moods_and_genres_category', encodeToken({ mood })),
  },
});

interface ChipSpec { title: string; selected: boolean; select: Endpoint; deselect: Endpoint }
export const chips = (specs: ChipSpec[]): Node<'chipCloudRenderer'> => ({
  chipCloudRenderer: {
    chips: specs.map((c) => ({
      chipCloudChipRenderer: {
        style: { styleType: 'STYLE_LARGE_TRANSLUCENT_AND_SELECTED_WHITE' },
        text: text(c.title), isSelected: c.selected, navigationEndpoint: c.select, onDeselectedCommand: c.deselect,
      },
    })),
    horizontalScrollable: true,
  },
});

export const continuations = (token: object): NextContinuation[] => [{ nextContinuationData: { continuation: encodeToken(token) } }];

interface SectionOptions { header?: RendererNode; next?: object }
export const sectionList = (contents: RendererNode[], { header, next }: SectionOptions = {}): Node<'sectionListRenderer'> => ({
  sectionListRenderer: { contents, ...(header && { header }), ...(next && { continuations: continuations(next) }) },
});
export const tab = (content: RendererNode): Node<'tabRenderer'> => ({ tabRenderer: { selected: true, content } });

export const singleColumn = (contents: RendererNode[], options?: SectionOptions): BrowseResponse => ({
  contents: { singleColumnBrowseResultsRenderer: { tabs: [tab(sectionList(contents, options))] } },
});
