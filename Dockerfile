# Image de production de Synalyse : un binaire, aucune autre dépendance que PostgreSQL.
FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
COPY tracker ./tracker
COPY web ./web
COPY vendor ./vendor
RUN cargo build --release --locked

FROM debian:trixie-slim
RUN useradd --system --uid 10001 --no-create-home synalyse \
    && install -d -o synalyse -g synalyse /var/lib/synalyse
COPY --from=build /src/target/release/synalyse /usr/local/bin/synalyse
USER synalyse
ENV SYNALYSE_LISTEN=0.0.0.0:8292 SYNALYSE_DATA_DIR=/var/lib/synalyse
VOLUME /var/lib/synalyse
EXPOSE 8292
ENTRYPOINT ["synalyse"]
# Le serveur refuse de démarrer sur un schéma en retard. Appliquez d'abord les migrations avec
# la même image : `docker run --rm -e SYNALYSE_DATABASE_URL=… -e SYNALYSE_DATABASE_OWNER_URL=… <image> migrate`,
# ou, pour un seul serveur, remplacez la commande par `serve --migrate` (hors migrations lourdes).
# Seul le rôle worker (SYNALYSE_ROLES, tous les rôles par défaut) a besoin de la seconde adresse :
# il tient les partitions mensuelles. Les serveurs `SYNALYSE_ROLES=web,ingest,query` s'en passent.
# Cette connexion est directe (ou pgBouncer en mode session) : la tâche tient des verrous de session.
# Le worker et `jobs run` montent le même volume de données (SYNALYSE_DATA_DIR) que les serveurs.
CMD ["serve"]
