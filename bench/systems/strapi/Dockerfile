# After the production Dockerfile in the documentation of Strapi, on Debian.
FROM node:24.24.0-bookworm-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202 AS build
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci
COPY . .
ENV NODE_ENV=production STRAPI_TELEMETRY_DISABLED=true
RUN npm run build

FROM node:24.24.0-bookworm-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202
WORKDIR /app
ENV NODE_ENV=production STRAPI_TELEMETRY_DISABLED=true
COPY --from=build --chown=node:node /app ./
RUN npm prune --omit=dev && mkdir -p public/uploads database/migrations && chown -R node:node public database && chown node:node /app
USER node
CMD ["node", "node_modules/@strapi/strapi/bin/strapi.js", "start"]
