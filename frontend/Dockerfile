FROM node:22-alpine AS builder
RUN corepack enable
WORKDIR /frontend
ARG VITE_API_BASE_URL=http://127.0.0.1:8787
ENV VITE_API_BASE_URL=${VITE_API_BASE_URL}
COPY package.json pnpm-lock.yaml* ./
RUN pnpm install
COPY . .
RUN pnpm run build

FROM nginx:1.27-alpine
COPY nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=builder /frontend/dist /usr/share/nginx/html
EXPOSE 80
CMD ["nginx", "-g", "daemon off;"]
