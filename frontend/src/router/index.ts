import { createRouter, createWebHistory } from 'vue-router';
import { getSession } from '../composables/session';

import MainView from '../views/MainView.vue';

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/', component: MainView },
    { path: '/scans', component: () => import('../views/HistoryView.vue') },
    // Keep links to the pages this one replaced working.
    { path: '/:old(overview|treemap|path)', redirect: (to) => ({ path: '/', query: to.query }) },
  ],
});

// Pages load their code when first opened, which fails once the session has ended. Loading the whole
// page instead makes the server ask the person to sign in.
router.onError(async (_error, to) => {
  const session = await getSession();
  if (session.sign_in_required && !session.signed_in) window.location.assign(to.fullPath);
});
