import { copyPage } from './page.mjs';

export default async function main(ctx) {
  return copyPage(ctx, 'title-url');
}
