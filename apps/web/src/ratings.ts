import type { LikeStatus, Node, RendererMap } from '@sdui/innertube-types';
import { dispatch } from './endpoints.ts';
import { library } from './library-store.ts';
import type { QueueItem } from './player-store.ts';

type LikeButton = RendererMap['likeButtonRenderer'];

/** The rating control inside a menu, or one worked out from its “Add to liked songs” entry. */
export function likeButtonOf(menu: Node<'menuRenderer'> | undefined, videoId?: string): LikeButton | undefined {
  const { items = [], topLevelButtons = [] } = menu?.menuRenderer ?? {};
  for (const n of topLevelButtons) if ('likeButtonRenderer' in n) return n.likeButtonRenderer;
  for (const n of items) {
    if (!('toggleMenuServiceItemRenderer' in n)) continue;
    const { defaultIcon, defaultServiceEndpoint, toggledServiceEndpoint } = n.toggleMenuServiceItemRenderer;
    // Songs that are already liked come with the entry the other way round
    if (defaultIcon?.iconType === 'UNFAVORITE' && defaultServiceEndpoint && toggledServiceEndpoint) {
      const target = { videoId };
      return { target, likeStatus: 'LIKE', serviceEndpoints: [toggledServiceEndpoint, defaultServiceEndpoint, { likeEndpoint: { status: 'DISLIKE', target } }] };
    }
    if (defaultIcon?.iconType !== 'FAVORITE') continue;
    const command = n.toggleMenuServiceItemRenderer.defaultServiceEndpoint;
    return { target: { videoId }, likeStatus: 'INDIFFERENT', likeCommand: command, dislikeNavigationEndpoint: command };
  }
  return undefined;
}
/** Pressing the active thumb takes the rating back. */
export function press(button: LikeButton, wanted: 'LIKE' | 'DISLIKE') {
  const status: LikeStatus = library.status(button) === wanted ? 'INDIFFERENT' : wanted;
  dispatch(button.serviceEndpoints?.find((e) => e.likeEndpoint?.status === status)
    ?? (wanted === 'LIKE' ? button.likeCommand : button.dislikeNavigationEndpoint));
}
export const likeButtonForItem = (item: QueueItem | undefined) => likeButtonOf(item?.menu, item?.videoId);
