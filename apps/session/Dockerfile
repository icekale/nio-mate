FROM alpine:3.23 AS browser
RUN apk add --no-cache nodejs chromium xvfb x11vnc font-wqy-zenhei font-liberation tzdata \
    && addgroup -S -g 10001 dash \
    && adduser -S -u 10001 -G dash -h /home/dash dash \
    && mkdir -p /data /keys \
    && chown dash:dash /data /keys
ENV TZ=Asia/Shanghai DISPLAY=:99 HOME=/tmp/dash
WORKDIR /app
USER dash

FROM alpine:3.23 AS build
RUN apk add --no-cache nodejs npm esbuild novnc
WORKDIR /build
COPY apps/session/package*.json ./
RUN npm ci --ignore-scripts --no-fund --no-audit
RUN esbuild /usr/share/novnc/core/rfb.js --bundle --format=esm --minify --outfile=/out/web/rfb.js
COPY package*.json /ui/
RUN npm --prefix /ui ci --omit=dev --ignore-scripts --no-fund --no-audit
COPY scripts/*.ts scripts/
COPY src/lib/ src/lib/
COPY apps/session/*.ts apps/session/
RUN esbuild apps/session/server.ts apps/session/browser.ts --bundle --platform=node \
    --target=node24 --external:playwright-core --out-extension:.js=.cjs --outdir=/out

WORKDIR /ui
COPY src/ src/
COPY apps/web/cars/ES6.webp apps/web/cars/
RUN esbuild src/modules.tsx --jsx=automatic --bundle --minify --splitting --format=esm \
    --target=es2022 --loader:.png=file --loader:.webp=file --outdir=/out/web/modules

FROM browser
COPY --from=build /build/node_modules ./node_modules
COPY --from=build /out/ ./
COPY apps/web/ ./web/
CMD ["node", "server.cjs"]
