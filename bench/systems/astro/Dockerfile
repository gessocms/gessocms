# Astro writes the pages, nginx sends them. The packages are those of ../emdash,
# which is made with Astro.
FROM node:24.24.0-bookworm-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202
WORKDIR /app
COPY emdash/package.json emdash/package-lock.json ./
RUN npm ci
COPY astro/publish.sh /usr/local/bin/publish
COPY astro/site ./site
ENV NODE_ENV=production ASTRO_TELEMETRY_DISABLED=1
CMD ["sleep", "infinity"]
