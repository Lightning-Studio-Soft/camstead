// CloudFront viewer-request function (cloudfront-js-2.0): every page has one
// URL. www goes to the apex, ".html" and trailing slashes are dropped.
function handler(event) {
  var request = event.request;
  var host = request.headers.host ? request.headers.host.value : '';
  var uri = request.uri;
  var target = uri;

  if (target !== '/' && target.endsWith('/')) target = target.replace(/\/+$/, '');
  if (target.endsWith('/index.html')) target = target.slice(0, -'index.html'.length) || '/';
  else if (target.endsWith('.html')) target = target.slice(0, -'.html'.length);
  if (target === '') target = '/';

  if (host.indexOf('www.') === 0 || target !== uri) {
    var apex = host.indexOf('www.') === 0 ? host.slice(4) : host;
    var query = Object.keys(request.querystring || {}).length ? '?' + Object.keys(request.querystring)
      .map(function (k) { return k + '=' + request.querystring[k].value; }).join('&') : '';
    return {
      statusCode: 301,
      statusDescription: 'Moved Permanently',
      headers: { location: { value: 'https://' + apex + target + query } },
    };
  }
  return request;
}
