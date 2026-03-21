import { createRouter, createWebHistory } from 'vue-router';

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
