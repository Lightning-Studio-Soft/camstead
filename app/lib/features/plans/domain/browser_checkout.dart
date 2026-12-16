import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';

/// What brought the app back while a Checkout or the Customer Portal was
/// open in the browser.
enum CheckoutReturn {
  /// The window came forward (focus) or the app resumed.
  focus,

  /// A `camstead://plans` link: mycamstead.com/plus/done after paying, or
  /// /plus after the portal.
  link,

  /// mycamstead.com/plus/canceled: `camstead://plans?checkout=canceled`.
  canceled;

  /// The return a camstead:// link means; null for any other link.
  static CheckoutReturn? fromLink(Uri uri) {
    if (uri.scheme != 'camstead' || uri.host != 'plans') return null;
    return uri.queryParameters['checkout'] == 'canceled' ? canceled : link;
  }
}

/// A store that sells in the browser: Stripe Checkout and its Customer
/// Portal (ADR 0110, computers). The cloud makes the page
/// (`PlansRepository.stripeCheckout`), the browser pays, and Stripe tells
/// the cloud. Nothing arrives on `PlanPurchases.updates`: the app asks the
/// cloud again when it comes back ([returns]).
abstract interface class BrowserCheckout {
  /// Opens [url] in the system's browser (Checkout, the portal). False
  /// when nothing opened it.
  Future<bool> openPage(Uri url);

  /// Each time the app may have come back from the browser.
  Stream<CheckoutReturn> get returns;
}

/// The cloud shows [productId] bought since [before]: a Checkout went
/// through (the webhook reached the cloud).
bool checkoutLanded(String productId, Entitlements before, Entitlements after) {
  if (PlanProducts.isConsumable(productId)) {
    return after.relay.topupBytes > before.relay.topupBytes;
  }
  final extra = PlanProducts.extraBytes(productId);
  if (extra > 0) {
    return after.relay.extraBytes == extra && before.relay.extraBytes != extra;
  }
  bool lifetime(Entitlements e) => e.plan == Plan.lifetime && e.isPaid;
  if (productId == PlanProducts.lifetime ||
      productId == PlanProducts.lifetimeFounder) {
    return lifetime(after) && !lifetime(before);
  }
  // Plus, monthly or yearly: a Stripe subscription that renews now, and
  // didn't before (a new one, or the other period).
  bool stripePlus(Entitlements e) =>
      e.plan == Plan.plus && e.isPaid && e.store == PlanStore.stripe;
  if (!stripePlus(after)) return false;
  return !stripePlus(before) ||
      before.productId != after.productId ||
      (!before.renews && after.renews);
}
