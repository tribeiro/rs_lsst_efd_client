###############
LSST EFD Client
###############

A rust version of the lsst_efd_client library.


Authentication
==============

``EfdAuth::new(alias)`` (or ``EfdAuth::new_blocking``) looks up the InfluxDB
connection information the same way the Python ``lsst-efd-client`` does:

1. **RSP Repertoire service discovery.** Used when
   ``/etc/nublado/discovery/v1.json`` exists and an access token is available in
   the ``ACCESS_TOKEN`` environment variable. Credentials are fetched from the
   alias' ``credentials_url`` with a ``Bearer`` token.
2. **Local credentials file.** Set ``EFDAUTH`` to the path of a JSON file with the
   response of the Repertoire ``/repertoire/discovery/influxdb`` endpoint (e.g.
   ``https://usdf-rsp.slac.stanford.edu/repertoire/discovery/influxdb``, opened in
   a browser authenticated to the RSP)::

       export EFDAUTH=~/.efdauth.json

3. **Segwarides** (deprecated, being turned off).

If a source is available but does not know the alias, an
``EfdAuthError::UnknownAlias`` error is returned and later sources are not tried.

Use ``EfdAuthConfig`` with ``EfdAuth::with_config`` to pass an explicit token,
credentials file, discovery path or Segwarides endpoint, and ``EfdAuth::list``
to list the available aliases.

Build InfluxDB requests from ``query_url()`` (or ``influxdb_url()``) rather than
from the host and port, since the path and port depend on the source::

    let auth = EfdAuth::new("usdf_efd").await?;
    let response = reqwest::Client::new()
        .get(auth.query_url())
        .basic_auth(auth.get_username(), Some(auth.get_password()))
        .query(&[("db", "efd"), ("q", "SHOW MEASUREMENTS")])
        .send()
        .await?;
