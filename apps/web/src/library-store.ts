import type { LikeStatus, LikeTarget, RendererMap } from '@sdui/innertube-types';
import { post } from './api.ts';
import { toast } from './toast.ts';

/**
 * Ratings made since the page loaded. Responses carry the status they were built with, so anything
 * drawn from an older response asks here first. Fires `change` for ratings, `edit` when pages need refetching.
 */
class LibraryStore extends EventTarget {
  #ratings = new Map<string, LikeStatus>();

  status({ target, likeStatus }: Pick<RendererMap['likeButtonRenderer'], 'target' | 'likeStatus'>): LikeStatus {
    return this.#ratings.get(target.videoId ?? '') ?? likeStatus;
  }
  rating(videoId: string | undefined) { return this.#ratings.get(videoId ?? ''); }

  async rate(target: LikeTarget, status: LikeStatus) {
    const { videoId } = target;
    const before = this.rating(videoId);
    if (videoId) this.#set(videoId, status);
    const endpoint = ({ LIKE: 'like/like', DISLIKE: 'like/dislike', INDIFFERENT: 'like/removelike' } as const)[status];
    const ok = await this.write(() => post(endpoint, { target }),
      videoId ? { LIKE: 'Saved to liked songs', DISLIKE: '', INDIFFERENT: 'Rating removed' }[status]
        : status === 'LIKE' ? 'Saved to library' : 'Removed from library');
    if (!ok && videoId) this.#set(videoId, before);
  }
  #set(videoId: string, status: LikeStatus | undefined) {
    if (status) this.#ratings.set(videoId, status);
    else this.#ratings.delete(videoId);
    this.dispatchEvent(new Event('change'));
  }

  /** Runs a call that changes the library, reports it, and has visible pages refetched. */
  async write<T>(call: () => Promise<T>, success: string): Promise<T | undefined> {
    try {
      const result = await call();
      if (success) toast(success);
      this.dispatchEvent(new Event('edit'));
      return result;
    } catch (error) {
      toast(error instanceof Error ? error.message : 'That didn’t work.');
      return undefined;
    }
  }
}
export const library = new LibraryStore();
