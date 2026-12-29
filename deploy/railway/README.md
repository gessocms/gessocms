# Railway

**Untested.** Nobody has deployed this yet. See [the table](../README.md).

Railway reads `railway.json` for the build and the health check. Volumes and
variables have to be set in the project.

1. Create a service from your fork, with the root directory `deploy/railway`.
2. Attach a volume to it with the mount path `/data`. Without the volume, each
   new deploy starts with an empty site: pages, pictures, people and backups are
   gone.
3. Under Networking, generate a domain with the target port `4848`.
4. Set these variables, then deploy:

```sh
PORT=4848
GESSO_ORIGIN=https://${{RAILWAY_PUBLIC_DOMAIN}}
GESSO_RP_ID=${{RAILWAY_PUBLIC_DOMAIN}}
GESSO_SECRET=<the output of: openssl rand -base64 24>
```

Save `GESSO_SECRET` in your password manager. A backup does not contain it, and
without it nobody can read the saved passwords and keys again.

`PORT` is for the health check of Railway. Gesso does not read it. With a domain
of your own, put it into `GESSO_ORIGIN` and `GESSO_RP_ID`. Leave serverless
sleeping off.
