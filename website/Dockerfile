# The PsiLink website (psilink.phaise.com): a dependency-free Node server.
FROM node:24-alpine
WORKDIR /site
COPY --chown=node:node . .
RUN mkdir -p /site/data && chown node:node /site/data
USER node
ENV NODE_ENV=production PORT=8080
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s CMD wget -qO- http://127.0.0.1:8080/healthz || exit 1
CMD ["node", "server.mjs"]
