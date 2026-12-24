import { createRouter, createWebHistory } from 'vue-router';
import { getSession } from '../composables/session';

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/', redirect: '/overview' },
    { path: '/overview', component: () => import('../views/OverviewView.vue') },
    { path: '/treemap', component: () => import('../views/TreemapView.vue') },
    { path: '/path', component: () => import('../views/PathView.vue') },
    { path: '/scans', component: () => import('../views/HistoryView.vue') },
  ],
});

// Pages load their code when first opened, which fails once the session has ended. Loading the whole
// page instead makes the server ask the person to sign in.
router.onError(async (_error, to) => {
  const session = await getSession();
  if (session.sign_in_required && !session.signed_in) window.location.assign(to.fullPath);
});
